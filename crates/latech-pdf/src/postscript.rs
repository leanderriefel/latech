//! Bounded PostScript execution for explicitly supplied dvips resources.
//! Native glyphs and supported paths are transported through actual procedures;
//! unsupported executed operators and external IO are errors.
use std::{collections::BTreeMap, rc::Rc};

mod device;
mod graphics;
mod pdfmark;
use device::PageDevice;
pub(super) use graphics::Draw;
use graphics::{Graphics, Mask, Saved};

const MAX_WORK: usize = 1_000_000;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_STACK: usize = 4096;
const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Null,
    Bool(bool),
    Int(i32),
    Real(f64),
    Name(Rc<str>, bool),
    Operator(Rc<str>),
    String(usize, usize, usize),
    PdfmarkFile(Rc<str>),
    Array(usize, bool),
    Dict(usize),
    PageDevice(usize),
    Save(usize),
    Mark,
}

#[derive(Clone)]
struct Composite<T> {
    global: bool,
    value: T,
}

enum Task {
    Execute(Value),
    Sequence(usize, usize),
    ForAll(Value, usize, Value),
    For(f64, f64, f64, bool, Value),
    Repeat(usize, Value),
    ImageMask(Mask),
}

pub(super) struct Vm {
    stack: Vec<Value>,
    dictionaries: Vec<Composite<BTreeMap<Rc<str>, Value>>>,
    arrays: Vec<Composite<Vec<Value>>>,
    strings: Vec<Composite<Vec<u8>>>,
    dictionary_stack: Vec<usize>,
    global: bool,
    work: usize,
    bytes: usize,
    graphics: Graphics,
    page_device: PageDevice,
    pdf_marks: Option<pdfmark::PdfMarkOutput>,
    saves: Vec<Option<Saved>>,
    tasks: Vec<Task>,
}

impl Vm {
    pub(super) fn new() -> Self {
        let strings = vec![
            Composite {
                global: true,
                value: b"LaTeCH bounded native source PDF backend".to_vec(),
            },
            Composite {
                global: false,
                value: Vec::new(),
            },
        ];
        let page_device = PageDevice::new(Value::String(strings.len() - 1, 0, 0));
        let mut vm = Self {
            stack: Vec::new(),
            dictionaries: Vec::new(),
            arrays: vec![Composite {
                global: true,
                value: Vec::new(),
            }],
            strings,
            dictionary_stack: vec![0, 2, 1],
            global: false,
            work: 0,
            bytes: 0,
            graphics: Graphics::new(),
            page_device,
            pdf_marks: None,
            saves: Vec::new(),
            tasks: Vec::new(),
        };
        for global in [true, false, true, false] {
            vm.dictionaries.push(Composite {
                global,
                value: BTreeMap::new(),
            });
        }
        for (name, value) in [
            ("systemdict", Value::Dict(0)),
            ("userdict", Value::Dict(1)),
            ("globaldict", Value::Dict(2)),
            ("statusdict", Value::Dict(3)),
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
            ("null", Value::Null),
        ] {
            vm.dictionaries[0].value.insert(name.into(), value);
        }
        vm.dictionaries[0].value.insert(
            "product".into(),
            Value::String(0, 0, vm.strings[0].value.len()),
        );
        vm
    }

    fn tick(&mut self) -> Result<(), String> {
        self.steps(1)
    }

    fn steps(&mut self, count: usize) -> Result<(), String> {
        self.work = self
            .work
            .checked_add(count)
            .ok_or("PostScript execution step overflow")?;
        if self.work > MAX_WORK {
            return Err("PostScript exceeds 1000000 execution/parser steps".into());
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes = self.check_allocation(bytes)?;
        Ok(())
    }

    fn check_allocation(&self, bytes: usize) -> Result<usize, String> {
        let total = self
            .bytes
            .checked_add(bytes)
            .ok_or("PostScript allocation overflow")?;
        if total > MAX_BYTES {
            return Err("PostScript exceeds 16 MiB cumulative allocation budget".into());
        }
        Ok(total)
    }

    fn push(&mut self, value: Value) -> Result<(), String> {
        if self.stack.len() == MAX_STACK {
            return Err("PostScript operand stack exceeds 4096 entries".into());
        }
        self.stack.push(value);
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, String> {
        self.stack
            .pop()
            .ok_or_else(|| "PostScript stackunderflow".into())
    }
    fn integer(&mut self) -> Result<i32, String> {
        match self.pop()? {
            Value::Int(n) => Ok(n),
            _ => Err("PostScript typecheck: integer required".into()),
        }
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.integer()?;
        usize::try_from(n)
            .ok()
            .filter(|n| *n <= MAX_STACK)
            .ok_or_else(|| "PostScript rangecheck: count must be 0..4096".into())
    }
    fn boolean(&mut self) -> Result<bool, String> {
        match self.pop()? {
            Value::Bool(n) => Ok(n),
            _ => Err("PostScript typecheck: boolean required".into()),
        }
    }
    fn key(&self, value: Value) -> Result<Rc<str>, String> {
        match value {
            Value::Name(n, _) => Ok(n),
            Value::String(id, start, len) => {
                std::str::from_utf8(&self.strings[id].value[start..start + len])
                    .map(Rc::from)
                    .map_err(|_| "PostScript dictionary string keys must be UTF-8".into())
            }
            _ => Err("PostScript dictionary key type is unsupported (name/string required)".into()),
        }
    }
    fn lookup(&self, key: &str) -> Option<Value> {
        self.dictionary_stack
            .iter()
            .rev()
            .find_map(|id| self.dictionaries[*id].value.get(key).cloned())
            .or_else(|| self.has_operator(key).then(|| Value::Operator(key.into())))
    }
    fn has_operator(&self, name: &str) -> bool {
        operator(name) || (name == "currentpagedevice" && self.pdf_marks.is_some())
    }
    fn global_value(&self, value: &Value) -> bool {
        match value {
            Value::Array(id, _) => self.arrays[*id].global,
            Value::String(id, ..) => self.strings[*id].global,
            Value::Dict(id) => self.dictionaries[*id].global,
            Value::PageDevice(_) => false,
            _ => true,
        }
    }
    fn store(&mut self, id: usize, key: Rc<str>, value: Value) -> Result<(), String> {
        if id == 0 {
            return Err("PostScript invalidaccess: systemdict is read-only".into());
        }
        if self.dictionaries[id].global && !self.global_value(&value) {
            return Err("PostScript invalidaccess: local composite in global dictionary".into());
        }
        if !self.dictionaries[id].value.contains_key(&key) {
            self.charge(key.len() + 96)?;
        }
        self.dictionaries[id].value.insert(key, value);
        Ok(())
    }
    fn array(&mut self, values: Vec<Value>, executable: bool) -> Result<Value, String> {
        self.charge(values.len() * std::mem::size_of::<Value>() + 32)?;
        if self.global && values.iter().any(|v| !self.global_value(v)) {
            return Err("PostScript invalidaccess: local composite in global array".into());
        }
        let id = self.arrays.len();
        self.arrays.push(Composite {
            global: self.global,
            value: values,
        });
        Ok(Value::Array(id, executable))
    }
    fn string(&mut self, bytes: Vec<u8>) -> Result<Value, String> {
        self.charge(bytes.len() + 32)?;
        let id = self.strings.len();
        let len = bytes.len();
        self.strings.push(Composite {
            global: self.global,
            value: bytes,
        });
        Ok(Value::String(id, 0, len))
    }

    pub(super) fn run_generated_file(&mut self, source: &[u8]) -> Result<(), String> {
        self.steps(source.len().div_ceil(64))?;
        self.run(source)
    }

    /// Execute incrementally: setglobal affects subsequently scanned procedures
    /// and strings, as it does in a PostScript file scanner.
    pub(super) fn run(&mut self, source: &[u8]) -> Result<(), String> {
        let mut cursor = 0;
        while let Some(value) = self
            .read(source, &mut cursor, 0)
            .map_err(|e| format!("{e} at byte {cursor}"))?
        {
            self.token(value)
                .map_err(|e| format!("{e} at byte {cursor}"))?;
        }
        Ok(())
    }

    fn read(
        &mut self,
        source: &[u8],
        cursor: &mut usize,
        depth: usize,
    ) -> Result<Option<Value>, String> {
        if depth > MAX_DEPTH {
            return Err("PostScript syntax nesting exceeds 128".into());
        }
        while *cursor < source.len() {
            let c = source[*cursor];
            if c == b'%' {
                while *cursor < source.len() && !matches!(source[*cursor], b'\r' | b'\n') {
                    *cursor += 1;
                }
            } else if whitespace(c) {
                *cursor += 1;
            } else {
                break;
            }
        }
        if *cursor == source.len() {
            return Ok(None);
        }
        self.tick()?;
        let c = source[*cursor];
        *cursor += 1;
        let value = match c {
            b'{' => {
                let mut values = Vec::new();
                loop {
                    // Let the same scanner skip whitespace/comments, but keep
                    // closing braces distinct from executable names.
                    let value = self
                        .read(source, cursor, depth + 1)?
                        .ok_or("PostScript syntaxerror: unclosed procedure")?;
                    if value == Value::Name("}".into(), true) {
                        break;
                    }
                    if values.len() == MAX_STACK {
                        return Err("PostScript procedure exceeds 4096 elements".into());
                    }
                    values.push(value);
                }
                self.array(values, true)?
            }
            b'}' if depth > 0 => Value::Name("}".into(), true),
            b'}' => return Err("PostScript syntaxerror: unexpected }".into()),
            b'(' => {
                let mut bytes = Vec::new();
                let mut nesting = 1usize;
                while nesting != 0 {
                    let c = *source
                        .get(*cursor)
                        .ok_or("PostScript syntaxerror: unclosed string")?;
                    *cursor += 1;
                    match c {
                        b'(' => {
                            nesting += 1;
                            bytes.push(c);
                        }
                        b')' => {
                            nesting -= 1;
                            if nesting != 0 {
                                bytes.push(c);
                            }
                        }
                        b'\\' => {
                            let escaped = *source
                                .get(*cursor)
                                .ok_or("PostScript syntaxerror: trailing string escape")?;
                            *cursor += 1;
                            match escaped {
                                b'n' => bytes.push(b'\n'),
                                b'r' => bytes.push(b'\r'),
                                b't' => bytes.push(b'\t'),
                                b'b' => bytes.push(8),
                                b'f' => bytes.push(12),
                                b'\n' => {}
                                b'\r' => {
                                    if source.get(*cursor) == Some(&b'\n') {
                                        *cursor += 1;
                                    }
                                }
                                b'0'..=b'7' => {
                                    let mut n = u16::from(escaped - b'0');
                                    for _ in 0..2 {
                                        if let Some(c @ b'0'..=b'7') = source.get(*cursor) {
                                            n = n * 8 + u16::from(*c - b'0');
                                            *cursor += 1;
                                        } else {
                                            break;
                                        }
                                    }
                                    bytes.push(n as u8);
                                }
                                other => bytes.push(other),
                            }
                        }
                        b'\r' => {
                            if source.get(*cursor) == Some(&b'\n') {
                                *cursor += 1;
                            }
                            bytes.push(b'\n');
                        }
                        other => bytes.push(other),
                    }
                    if nesting > MAX_DEPTH || bytes.len() > 65535 {
                        return Err("PostScript string exceeds nesting/65535-byte bound".into());
                    }
                }
                self.string(bytes)?
            }
            b'<' if source.get(*cursor) != Some(&b'<') => {
                let mut bytes = Vec::new();
                let mut high = None;
                loop {
                    let c = *source
                        .get(*cursor)
                        .ok_or("PostScript syntaxerror: unclosed hex string")?;
                    *cursor += 1;
                    if c == b'>' {
                        break;
                    }
                    if whitespace(c) {
                        continue;
                    }
                    let digit = (c as char)
                        .to_digit(16)
                        .ok_or("PostScript syntaxerror: invalid hex string")?
                        as u8;
                    if bytes.len() == 65535 {
                        return Err("PostScript hex string exceeds 65535 bytes".into());
                    }
                    if let Some(h) = high.take() {
                        bytes.push(h * 16 + digit);
                    } else {
                        high = Some(digit);
                    }
                }
                if let Some(h) = high {
                    bytes.push(h * 16);
                }
                self.string(bytes)?
            }
            b'<' | b'>' if source.get(*cursor) == Some(&c) => {
                *cursor += 1;
                Value::Name(if c == b'<' { "<<" } else { ">>" }.into(), true)
            }
            b'[' | b']' => Value::Name((c as char).to_string().into(), true),
            b')' | b'<' | b'>' => return Err("PostScript syntaxerror: unmatched delimiter".into()),
            _ => {
                let literal = c == b'/';
                let start = if literal { *cursor } else { *cursor - 1 };
                if literal && source.get(*cursor) == Some(&b'/') {
                    return Err("PostScript immediate-name syntax is not implemented".into());
                }
                while *cursor < source.len() && !delimiter(source[*cursor]) {
                    *cursor += 1;
                }
                let bytes = &source[start..*cursor];
                if bytes.len() > 127 {
                    return Err("PostScript name exceeds 127 bytes".into());
                }
                let name =
                    std::str::from_utf8(bytes).map_err(|_| "PostScript names must be UTF-8")?;
                self.charge(name.len() + 24)?;
                if !literal {
                    if let Ok(n) = name.parse::<i32>() {
                        Value::Int(n)
                    } else if let Ok(n) = name.parse::<f64>() {
                        if !n.is_finite() {
                            return Err("PostScript nonfinite number".into());
                        }
                        Value::Real(n)
                    } else {
                        Value::Name(name.into(), true)
                    }
                } else {
                    Value::Name(name.into(), false)
                }
            }
        };
        Ok(Some(value))
    }

    fn token(&mut self, value: Value) -> Result<(), String> {
        // Execution is iterative, including nested procedures. Keep only the
        // bounded stack's capacity between tokens, never its pending work.
        let mut tasks = std::mem::take(&mut self.tasks);
        let result = self.execute_token(value, &mut tasks);
        tasks.clear();
        self.tasks = tasks;
        result
    }

    fn execute_token(&mut self, value: Value, tasks: &mut Vec<Task>) -> Result<(), String> {
        self.schedule_token(value, tasks)?;
        while let Some(task) = tasks.pop() {
            self.tick()?;
            match task {
                Task::Execute(Value::Name(name, true)) => {
                    let found = self
                        .lookup(&name)
                        .ok_or_else(|| format!("PostScript undefined executable name {name:?}"))?;
                    tasks.push(Task::Execute(found));
                }
                Task::Execute(Value::Operator(name)) => self
                    .operation(&name, tasks)
                    .map_err(|e| format!("{e} (operator {name})"))?,
                Task::Execute(Value::Array(id, true)) => tasks.push(Task::Sequence(id, 0)),
                Task::Execute(other) => self.push(other)?,
                Task::Sequence(id, index) => {
                    if let Some(value) = self.arrays[id].value.get(index).cloned() {
                        tasks.push(Task::Sequence(id, index + 1));
                        self.schedule_token(value, tasks)?;
                    }
                }
                Task::ForAll(source, index, procedure) => {
                    let value = match source {
                        Value::Array(id, _) => self.arrays[id].value.get(index).cloned(),
                        Value::String(id, start, len) => (index < len)
                            .then(|| Value::Int(i32::from(self.strings[id].value[start + index]))),
                        _ => unreachable!(),
                    };
                    if let Some(value) = value {
                        self.push(value)?;
                        tasks.push(Task::ForAll(source, index + 1, procedure.clone()));
                        tasks.push(Task::Execute(procedure));
                    }
                }
                Task::For(next, step, limit, integer, procedure) => {
                    if (step >= 0.0 && next <= limit) || (step < 0.0 && next >= limit) {
                        self.push(
                            if integer && next >= i32::MIN as f64 && next <= i32::MAX as f64 {
                                Value::Int(next as i32)
                            } else {
                                Value::Real(next)
                            },
                        )?;
                        let following = next + step;
                        if !following.is_finite() {
                            return Err("PostScript for overflow".into());
                        }
                        tasks.push(Task::For(
                            following,
                            step,
                            limit,
                            integer,
                            procedure.clone(),
                        ));
                        tasks.push(Task::Execute(procedure));
                    }
                }
                Task::Repeat(count, procedure) => {
                    if count != 0 {
                        tasks.push(Task::Repeat(count - 1, procedure.clone()));
                        tasks.push(Task::Execute(procedure));
                    }
                }
                Task::ImageMask(mask) => self.finish_mask(mask)?,
            }
            if tasks.len() > MAX_DEPTH {
                return Err("PostScript execution stack exceeds 128 frames".into());
            }
        }
        Ok(())
    }
    fn schedule_token(&mut self, value: Value, tasks: &mut Vec<Task>) -> Result<(), String> {
        if matches!(value, Value::Name(_, true) | Value::Operator(_)) {
            tasks.push(Task::Execute(value));
            Ok(())
        } else {
            self.push(value)
        }
    }

    fn bind(&mut self, id: usize, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("PostScript bind nesting exceeds 128".into());
        }
        for index in 0..self.arrays[id].value.len() {
            self.tick()?;
            match self.arrays[id].value[index].clone() {
                Value::Name(name, true) => {
                    if let Some(value @ Value::Operator(_)) = self.lookup(&name) {
                        self.arrays[id].value[index] = value;
                    }
                }
                Value::Array(child, true) => self.bind(child, depth + 1)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn operation(&mut self, name: &str, tasks: &mut Vec<Task>) -> Result<(), String> {
        match name {
            "pop" => {
                self.pop()?;
            }
            "dup" => {
                let v = self
                    .stack
                    .last()
                    .cloned()
                    .ok_or("PostScript stackunderflow")?;
                self.push(v)?;
            }
            "exch" => {
                let a = self.pop()?;
                let b = self.pop()?;
                self.push(a)?;
                self.push(b)?;
            }
            "clear" => self.stack.clear(),
            "count" => self.push(Value::Int(self.stack.len() as i32))?,
            "index" => {
                let n = self.count()?;
                let v = self
                    .stack
                    .len()
                    .checked_sub(n + 1)
                    .and_then(|i| self.stack.get(i))
                    .cloned()
                    .ok_or("PostScript stackunderflow")?;
                self.push(v)?;
            }
            "roll" => {
                let shift = self.integer()?;
                let n = self.count()?;
                let start = self
                    .stack
                    .len()
                    .checked_sub(n)
                    .ok_or("PostScript stackunderflow")?;
                if n != 0 {
                    self.stack[start..].rotate_right(shift.rem_euclid(n as i32) as usize);
                }
            }
            "copy" => {
                let n = self.count()?;
                let start = self
                    .stack
                    .len()
                    .checked_sub(n)
                    .ok_or("PostScript stackunderflow")?;
                let values = self.stack[start..].to_vec();
                for v in values {
                    self.push(v)?;
                }
            }
            "dict" => {
                self.count()?;
                self.charge(64)?;
                let id = self.dictionaries.len();
                self.dictionaries.push(Composite {
                    global: self.global,
                    value: BTreeMap::new(),
                });
                self.push(Value::Dict(id))?;
            }
            "begin" => {
                let Value::Dict(id) = self.pop()? else {
                    return Err("PostScript typecheck: dictionary required".into());
                };
                if self.dictionary_stack.len() == MAX_DEPTH {
                    return Err("PostScript dictionary stack exceeds 128".into());
                }
                self.dictionary_stack.push(id);
            }
            "end" => {
                if self.dictionary_stack.len() <= 3 {
                    return Err("PostScript dictstackunderflow".into());
                }
                self.dictionary_stack.pop();
            }
            "currentdict" => self.push(Value::Dict(*self.dictionary_stack.last().unwrap()))?,
            "countdictstack" => self.push(Value::Int(self.dictionary_stack.len() as i32))?,
            "def" | "store" => {
                let value = self.pop()?;
                let raw = self.pop()?;
                let key = self.key(raw)?;
                let id = if name == "store" {
                    self.dictionary_stack
                        .iter()
                        .rev()
                        .find(|id| {
                            self.dictionaries[**id].value.contains_key(&key)
                                || (**id == 0 && self.has_operator(&key))
                        })
                        .copied()
                } else {
                    None
                }
                .unwrap_or(*self.dictionary_stack.last().unwrap());
                self.store(id, key, value)?;
            }
            "load" => {
                let raw = self.pop()?;
                let key = self.key(raw)?;
                let value = self
                    .lookup(&key)
                    .ok_or_else(|| format!("PostScript undefined {key:?}"))?;
                self.push(value)?;
            }
            "where" => {
                let raw = self.pop()?;
                let key = self.key(raw)?;
                let found = self
                    .dictionary_stack
                    .iter()
                    .rev()
                    .find(|id| self.dictionaries[**id].value.contains_key(&key))
                    .copied()
                    .or_else(|| self.has_operator(&key).then_some(0));
                if let Some(id) = found {
                    self.push(Value::Dict(id))?;
                    self.push(Value::Bool(true))?;
                } else {
                    self.push(Value::Bool(false))?;
                }
            }
            "known" | "undef" => {
                let raw = self.pop()?;
                let key = self.key(raw)?;
                match (self.pop()?, name) {
                    (Value::Dict(id), "known") => self.push(Value::Bool(
                        self.dictionaries[id].value.contains_key(&key)
                            || (id == 0 && self.has_operator(&key)),
                    ))?,
                    (Value::PageDevice(id), "known") => {
                        self.page_device.get(id, &key)?;
                        self.push(Value::Bool(true))?;
                    }
                    (Value::Dict(0), _) => {
                        return Err("PostScript invalidaccess: systemdict is read-only".into());
                    }
                    (Value::PageDevice(_), _) => return Err(device::READ_ONLY.into()),
                    (Value::Dict(id), _) => {
                        self.dictionaries[id].value.remove(&key);
                    }
                    _ => return Err("PostScript typecheck: dictionary required".into()),
                }
            }
            "put" => {
                let value = self.pop()?;
                let key = self.pop()?;
                let object = self.pop()?;
                match object {
                    Value::Dict(id) => {
                        let key = self.key(key)?;
                        self.store(id, key, value)?;
                    }
                    Value::PageDevice(_) => return Err(device::READ_ONLY.into()),
                    Value::Array(id, _) => {
                        let Value::Int(i) = key else {
                            return Err("PostScript typecheck: integer index required".into());
                        };
                        if self.arrays[id].global && !self.global_value(&value) {
                            return Err(
                                "PostScript invalidaccess: local composite in global array".into(),
                            );
                        }
                        let target = usize::try_from(i)
                            .ok()
                            .and_then(|i| self.arrays[id].value.get_mut(i))
                            .ok_or("PostScript rangecheck")?;
                        *target = value;
                    }
                    Value::String(id, start, len) => {
                        if id == 0 {
                            return Err(
                                "PostScript invalidaccess: product string is read-only".into()
                            );
                        }
                        let Value::Int(index) = key else {
                            return Err("PostScript typecheck: string index".into());
                        };
                        let Value::Int(byte) = value else {
                            return Err("PostScript typecheck: string byte".into());
                        };
                        let index = usize::try_from(index)
                            .ok()
                            .filter(|i| *i < len)
                            .ok_or("PostScript rangecheck: string index")?;
                        self.strings[id].value[start + index] =
                            u8::try_from(byte).map_err(|_| "PostScript rangecheck: string byte")?;
                    }
                    _ => {
                        return Err(
                            "PostScript typecheck: put requires dictionary, array or string".into(),
                        );
                    }
                }
            }
            "get" => {
                let key = self.pop()?;
                let object = self.pop()?;
                let value = match object {
                    Value::Dict(id) => {
                        let key = self.key(key)?;
                        self.dictionaries[id]
                            .value
                            .get(&key)
                            .cloned()
                            .or_else(|| {
                                (id == 0 && self.has_operator(&key))
                                    .then(|| Value::Operator(key.clone()))
                            })
                            .ok_or("PostScript undefined dictionary key")?
                    }
                    Value::PageDevice(id) => self.page_device.get(id, &self.key(key)?)?.clone(),
                    Value::Array(id, _) => {
                        let Value::Int(i) = key else {
                            return Err("PostScript typecheck: integer index required".into());
                        };
                        usize::try_from(i)
                            .ok()
                            .and_then(|i| self.arrays[id].value.get(i))
                            .cloned()
                            .ok_or("PostScript rangecheck")?
                    }
                    Value::String(id, start, len) => {
                        let Value::Int(i) = key else {
                            return Err("PostScript typecheck: integer index required".into());
                        };
                        Value::Int(i32::from(
                            *usize::try_from(i)
                                .ok()
                                .filter(|i| *i < len)
                                .and_then(|i| self.strings[id].value.get(start + i))
                                .ok_or("PostScript rangecheck")?,
                        ))
                    }
                    _ => return Err("PostScript typecheck: get requires composite".into()),
                };
                self.push(value)?;
            }
            "setglobal" => self.global = self.boolean()?,
            "currentglobal" => self.push(Value::Bool(self.global))?,
            "gcheck" => {
                let value = self.pop()?;
                self.push(Value::Bool(self.global_value(&value)))?;
            }
            "array" => {
                let n = self.count()?;
                let v = self.array(vec![Value::Null; n], false)?;
                self.push(v)?;
            }
            "string" => {
                let n = self.integer()?;
                if !(0..=65535).contains(&n) {
                    return Err("PostScript string size exceeds 65535".into());
                }
                let v = self.string(vec![0; n as usize])?;
                self.push(v)?;
            }
            "[" | "<<" | "mark" => self.push(Value::Mark)?,
            "]" | ">>" => {
                let start = self
                    .stack
                    .iter()
                    .rposition(|v| *v == Value::Mark)
                    .ok_or("PostScript unmatchedmark")?;
                let values = self.stack.split_off(start + 1);
                self.stack.pop();
                if name == "]" {
                    let v = self.array(values, false)?;
                    self.push(v)?;
                } else {
                    if !values.len().is_multiple_of(2) {
                        return Err("PostScript rangecheck: odd dictionary constructor".into());
                    }
                    self.charge(64)?;
                    let id = self.dictionaries.len();
                    self.dictionaries.push(Composite {
                        global: self.global,
                        value: BTreeMap::new(),
                    });
                    for pair in values.chunks_exact(2) {
                        let key = self.key(pair[0].clone())?;
                        self.store(id, key, pair[1].clone())?;
                    }
                    self.push(Value::Dict(id))?;
                }
            }
            "length" => {
                let v = self.pop()?;
                let n = match v {
                    Value::Array(id, _) => self.arrays[id].value.len(),
                    Value::String(_, _, len) => len,
                    Value::Dict(0) => {
                        return Err("PostScript systemdict enumeration is not implemented".into());
                    }
                    Value::Dict(id) => self.dictionaries[id].value.len(),
                    Value::PageDevice(_) => return Err(device::NO_ENUMERATION.into()),
                    Value::Name(n, _) => n.len(),
                    _ => return Err("PostScript typecheck: length".into()),
                };
                self.push(Value::Int(n as i32))?;
            }
            "getinterval" => {
                let n = self.count()?;
                let start = self.count()?;
                let v = self.pop()?;
                let Value::String(id, offset, len) = v else {
                    return Err("PostScript getinterval supports strings only".into());
                };
                if start > len || n > len - start {
                    return Err("PostScript rangecheck".into());
                }
                self.push(Value::String(id, offset + start, n))?;
            }
            "bind" => {
                let v = self.pop()?;
                let Value::Array(id, true) = v else {
                    return Err("PostScript typecheck: bind requires procedure".into());
                };
                self.bind(id, 0)?;
                self.push(v)?;
            }
            "exec" => {
                let v = self.pop()?;
                if matches!(v, Value::String(..)) {
                    return Err("PostScript executable string scanning is not implemented".into());
                }
                tasks.push(Task::Execute(v));
            }
            "if" => {
                let p = self.procedure()?;
                if self.boolean()? {
                    tasks.push(Task::Execute(p));
                }
            }
            "ifelse" => {
                let no = self.procedure()?;
                let yes = self.procedure()?;
                let p = if self.boolean()? { yes } else { no };
                tasks.push(Task::Execute(p));
            }
            "forall" => {
                let p = self.procedure()?;
                let v = self.pop()?;
                if matches!(v, Value::PageDevice(_)) {
                    return Err(device::NO_ENUMERATION.into());
                }
                if !matches!(v, Value::Array(..) | Value::String(..)) {
                    return Err("PostScript forall supports arrays/strings only".into());
                }
                tasks.push(Task::ForAll(v, 0, p));
            }
            "for" => {
                let p = self.procedure()?;
                let limit = self.pop()?;
                let step = self.pop()?;
                let start = self.pop()?;
                let integer = matches!(
                    (&start, &step, &limit),
                    (Value::Int(_), Value::Int(_), Value::Int(_))
                );
                tasks.push(Task::For(
                    number(&start)?,
                    number(&step)?,
                    number(&limit)?,
                    integer,
                    p,
                ));
            }
            "repeat" => {
                let p = self.procedure()?;
                let n = self.integer()?;
                if n < 0 {
                    return Err("PostScript rangecheck: negative repeat".into());
                }
                tasks.push(Task::Repeat(n as usize, p));
            }
            "exit" => {
                let index = tasks
                    .iter()
                    .rposition(|t| matches!(t, Task::ForAll(..) | Task::For(..) | Task::Repeat(..)))
                    .ok_or("PostScript invalidexit")?;
                tasks.truncate(index);
            }
            "eq" | "ne" => {
                let b = self.pop()?;
                let a = self.pop()?;
                let eq = match (&a, &b) {
                    (Value::String(a, sa, la), Value::String(b, sb, lb)) => {
                        self.strings[*a].value[*sa..*sa + *la]
                            == self.strings[*b].value[*sb..*sb + *lb]
                    }
                    (Value::Int(a), Value::Real(b)) | (Value::Real(b), Value::Int(a)) => {
                        f64::from(*a) == *b
                    }
                    (Value::Name(a, _), Value::Name(b, _)) => a == b,
                    (Value::Name(name, _), Value::String(id, start, len))
                    | (Value::String(id, start, len), Value::Name(name, _)) => {
                        name.as_bytes() == &self.strings[*id].value[*start..*start + *len]
                    }
                    _ => a == b,
                };
                self.push(Value::Bool(eq == (name == "eq")))?;
            }
            "add" | "sub" | "mul" | "div" | "lt" | "le" | "gt" | "ge" => {
                let bv = self.pop()?;
                let av = self.pop()?;
                let a = number(&av)?;
                let b = number(&bv)?;
                if matches!(name, "lt" | "le" | "gt" | "ge") {
                    self.push(Value::Bool(match name {
                        "lt" => a < b,
                        "le" => a <= b,
                        "gt" => a > b,
                        _ => a >= b,
                    }))?;
                } else {
                    if name == "div" && b == 0.0 {
                        return Err("PostScript undefinedresult: division by zero".into());
                    }
                    let n = match name {
                        "add" => a + b,
                        "sub" => a - b,
                        "mul" => a * b,
                        _ => a / b,
                    };
                    if !n.is_finite() {
                        return Err("PostScript undefinedresult: arithmetic overflow".into());
                    }
                    let int = name != "div"
                        && matches!((&av, &bv), (Value::Int(_), Value::Int(_)))
                        && n >= f64::from(i32::MIN)
                        && n <= f64::from(i32::MAX);
                    self.push(if int {
                        Value::Int(n as i32)
                    } else {
                        Value::Real(n)
                    })?;
                }
            }
            "neg" | "abs" => {
                let v = self.pop()?;
                let n = number(&v)?;
                let n = if name == "neg" { -n } else { n.abs() };
                self.push(if matches!(v, Value::Int(_)) && n <= f64::from(i32::MAX) {
                    Value::Int(n as i32)
                } else {
                    Value::Real(n)
                })?;
            }
            "not" => {
                let v = self.pop()?;
                self.push(match v {
                    Value::Bool(b) => Value::Bool(!b),
                    Value::Int(n) => Value::Int(!n),
                    _ => return Err("PostScript typecheck: not".into()),
                })?;
            }
            "or" => {
                let b = self.pop()?;
                let a = self.pop()?;
                self.push(match (a, b) {
                    (Value::Bool(a), Value::Bool(b)) => Value::Bool(a | b),
                    (Value::Int(a), Value::Int(b)) => Value::Int(a | b),
                    _ => return Err("PostScript typecheck: or".into()),
                })?;
            }
            "type" => {
                let kind = match self.pop()? {
                    Value::Null => "nulltype",
                    Value::Bool(_) => "booleantype",
                    Value::Int(_) => "integertype",
                    Value::Real(_) => "realtype",
                    Value::Name(..) => "nametype",
                    Value::Operator(_) => "operatortype",
                    Value::String(..) => "stringtype",
                    Value::Array(..) => "arraytype",
                    Value::Dict(_) | Value::PageDevice(_) => "dicttype",
                    Value::Save(_) => "savetype",
                    Value::Mark => "marktype",
                    Value::PdfmarkFile(_) => "filetype",
                };
                self.charge(kind.len() + 24)?;
                self.push(Value::Name(kind.into(), false))?;
            }
            "search" => self.search()?,
            "pdfmark" => self.pdfmark()?,
            "file" => self.pdfmark_file_operand()?,
            "currentpagedevice" => self.current_page_device()?,
            "setpagedevice" => self.set_page_device()?,
            "cvn" => {
                let Value::String(id, start, len) = self.pop()? else {
                    return Err("PostScript typecheck: cvn".into());
                };
                let bytes = &self.strings[id].value[start..start + len];
                if bytes.len() > 127 {
                    return Err("PostScript limitcheck: cvn name length".into());
                }
                let name: Rc<str> = std::str::from_utf8(bytes)
                    .map_err(|_| "PostScript cvn requires UTF-8")?
                    .into();
                self.charge(name.len() + 24)?;
                self.push(Value::Name(name, false))?;
            }
            "cvrs" => {
                let Value::String(id, start, len) = self.pop()? else {
                    return Err("PostScript typecheck: cvrs string".into());
                };
                if id == 0 {
                    return Err("PostScript invalidaccess: product string is read-only".into());
                }
                let radix = self.integer()?;
                let n = self.integer()?;
                if !(2..=36).contains(&radix) {
                    return Err("PostScript rangecheck: cvrs radix".into());
                }
                let negative = radix == 10 && n < 0;
                let mut n = if negative {
                    n.unsigned_abs()
                } else {
                    u32::from_ne_bytes(n.to_ne_bytes())
                };
                let mut digits = Vec::new();
                loop {
                    digits
                        .push(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(n % radix as u32) as usize]);
                    n /= radix as u32;
                    if n == 0 {
                        break;
                    }
                }
                digits.reverse();
                if negative {
                    digits.insert(0, b'-');
                }
                if digits.len() > len {
                    return Err("PostScript rangecheck: cvrs string capacity".into());
                }
                self.strings[id].value[start..start + digits.len()].copy_from_slice(&digits);
                self.push(Value::String(id, start, digits.len()))?;
            }
            "round" => {
                let v = self.pop()?;
                self.push(match v {
                    Value::Int(_) => v,
                    _ => Value::Real((number(&v)? + 0.5).floor()),
                })?;
            }
            name if graphics::operator(name) => self.graphics_operation(name, tasks)?,
            _ => {
                return Err(format!(
                    "unsupported executed PostScript operator {name:?}; graphics, external IO and unimplemented language operators are not ignored"
                ));
            }
        }
        Ok(())
    }
    fn procedure(&mut self) -> Result<Value, String> {
        let p = self.pop()?;
        if matches!(p, Value::Array(_, true)) {
            Ok(p)
        } else {
            Err("PostScript typecheck: executable array required".into())
        }
    }

    fn search(&mut self) -> Result<(), String> {
        let Value::String(needle, needle_start, needle_len) = self.pop()? else {
            return Err("PostScript typecheck: search requires two strings".into());
        };
        let Value::String(source, start, len) = self.pop()? else {
            return Err("PostScript typecheck: search requires two strings".into());
        };
        let found = if needle_len == 0 {
            Some(0)
        } else {
            self.steps((len + 1).saturating_sub(needle_len) * needle_len)?;
            let needle = &self.strings[needle].value[needle_start..needle_start + needle_len];
            self.strings[source].value[start..start + len]
                .windows(needle_len)
                .position(|window| window == needle)
        };
        if let Some(position) = found {
            let end = position + needle_len;
            self.push(Value::String(source, start + end, len - end))?;
            self.push(Value::String(source, start + position, needle_len))?;
            self.push(Value::String(source, start, position))?;
        } else {
            self.push(Value::String(source, start, len))?;
        }
        self.push(Value::Bool(found.is_some()))
    }

    pub(super) fn protect_bootstrap(&mut self) -> Result<(), String> {
        self.balanced()?;
        let Some(Value::Dict(_)) = self.lookup("TeXDict") else {
            return Err("PostScript bootstrap did not define TeXDict".into());
        };
        Ok(())
    }
    pub(super) fn balanced(&self) -> Result<(), String> {
        if self.dictionary_stack != [0, 2, 1] || !self.stack.is_empty() {
            return Err(
                "PostScript prolog must finish with an empty operand stack and userdict context"
                    .into(),
            );
        }
        if self.global {
            return Err("PostScript prolog must restore local allocation mode".into());
        }
        Ok(())
    }
    pub(super) fn validate_native_paint(&self) -> Result<(), String> {
        self.balanced()?;
        let Some(Value::Dict(_)) = self.lookup("TeXDict") else {
            return Err("PostScript header removed TeXDict".into());
        };
        Ok(())
    }
}

fn number(v: &Value) -> Result<f64, String> {
    match v {
        Value::Int(n) => Ok(f64::from(*n)),
        Value::Real(n) => Ok(*n),
        _ => Err("PostScript typecheck: number required".into()),
    }
}
fn whitespace(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}
fn delimiter(c: u8) -> bool {
    whitespace(c) || b"()<>[]{}/%".contains(&c)
}
fn operator(name: &str) -> bool {
    graphics::operator(name)
        || matches!(
            name,
            "pop"
                | "dup"
                | "exch"
                | "clear"
                | "count"
                | "index"
                | "roll"
                | "copy"
                | "dict"
                | "begin"
                | "end"
                | "currentdict"
                | "countdictstack"
                | "def"
                | "store"
                | "load"
                | "where"
                | "known"
                | "undef"
                | "put"
                | "get"
                | "setglobal"
                | "currentglobal"
                | "gcheck"
                | "array"
                | "string"
                | "["
                | "]"
                | "<<"
                | ">>"
                | "mark"
                | "length"
                | "getinterval"
                | "bind"
                | "exec"
                | "if"
                | "ifelse"
                | "forall"
                | "exit"
                | "eq"
                | "ne"
                | "add"
                | "sub"
                | "mul"
                | "div"
                | "lt"
                | "le"
                | "gt"
                | "ge"
                | "neg"
                | "abs"
                | "not"
                | "or"
                | "search"
                | "translate"
                | "scale"
                | "rotate"
                | "concat"
                | "matrix"
                | "currentmatrix"
                | "defaultmatrix"
                | "setmatrix"
                | "transform"
                | "itransform"
                | "round"
                | "gsave"
                | "grestore"
                | "save"
                | "restore"
                | "moveto"
                | "rmoveto"
                | "lineto"
                | "rlineto"
                | "curveto"
                | "currentpoint"
                | "newpath"
                | "closepath"
                | "fill"
                | "stroke"
                | "clip"
                | "setcolor"
                | "setgray"
                | "setrgbcolor"
                | "setcmykcolor"
                | "setfont"
                | "findfont"
                | "definefont"
                | "show"
                | "showpage"
                | "setcachedevice"
                | "imagemask"
                | "file"
                | "run"
                | "deletefile"
                | "renamefile"
                | "print"
                | "=="
                | "="
                | "quit"
                | "setpagedevice"
                | "pdfmark"
                | "type"
                | "cvx"
                | "cvlit"
                | "cvs"
                | "cvrs"
                | "cvn"
                | "for"
                | "loop"
                | "repeat"
                | "readonly"
                | "noaccess"
                | "executeonly"
                | "putinterval"
        )
}
