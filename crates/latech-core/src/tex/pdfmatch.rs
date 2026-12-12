//! Byte-oriented extended regular expressions for pdfTeX's \pdfmatch.
//! Ordered Thompson threads keep the first capture history for each state
//! while the search keeps the longest match at the earliest starting byte.

use std::{collections::HashSet, rc::Rc};

type Slots = Vec<Option<(usize, usize)>>;
type MatchResult<T> = Result<T, &'static str>;

const INVALID: &str = "invalid regular expression";
const TOO_LARGE: &str = "unsupported regular expression size or nesting depth";
const TOO_COMPLEX: &str = "unsupported regular expression work limit";
const MAX_CODE: usize = 65_536;
const MAX_DEPTH: usize = 64;

pub(super) fn find(
    pattern: &[u8],
    subject: &[u8],
    icase: bool,
    captures: usize,
) -> MatchResult<Option<Slots>> {
    // pdfTeX passes two NUL-terminated strings to regcomp and regexec.
    let mut regex = Parser {
        pattern: c_string(pattern),
        icase,
        groups: 0,
        closed: [false; 10],
        variable_loop: [false; 10],
        max_ref: 0,
        code: Vec::new(),
        budget: MAX_CODE * 8,
    };
    if regex.pattern.len() > MAX_CODE {
        return Err(TOO_LARGE);
    }
    regex.expression(0)?;
    let count = captures.min(regex.groups + 1);
    let mut result = regex.search(c_string(subject), count.max(regex.max_ref + 1))?;
    if let Some(slots) = &mut result {
        slots.truncate(count);
    }
    Ok(result)
}

fn c_string(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

#[derive(Clone, Copy)]
enum Op {
    Byte(ByteSet),
    Assert(u8),
    Open(usize),
    Close(usize, bool),
    Reference(usize),
    // Offsets are relative to the following instruction so repeating a
    // compiled group can copy its instructions without relocating jumps.
    Fork(usize),
    Jump(usize),
    Repeat(usize),
}

struct Parser<'a> {
    pattern: &'a [u8],
    icase: bool,
    groups: usize,
    closed: [bool; 10],
    variable_loop: [bool; 10],
    max_ref: usize,
    code: Vec<Op>,
    budget: usize,
}

impl Parser<'_> {
    fn take(&mut self, byte: u8) -> bool {
        if self.pattern.first() != Some(&byte) {
            return false;
        }
        self.pattern = &self.pattern[1..];
        true
    }

    fn next(&mut self) -> MatchResult<u8> {
        let (&byte, rest) = self.pattern.split_first().ok_or(INVALID)?;
        self.pattern = rest;
        Ok(byte)
    }

    fn expression(&mut self, depth: usize) -> MatchResult<()> {
        if depth > MAX_DEPTH {
            return Err(TOO_LARGE);
        }
        let mut jumps = Vec::new();
        loop {
            let start = self.code.len();
            while let Some(&byte) = self.pattern.first() {
                if byte == b'|' || (depth > 0 && byte == b')') {
                    break;
                }
                let atom = self.code.len();
                self.atom(depth)?;
                while let Some(&op @ (b'*' | b'+' | b'?' | b'{')) = self.pattern.first() {
                    if matches!(self.code.get(atom), Some(Op::Assert(_))) {
                        return Err(INVALID);
                    }
                    self.next()?;
                    let (min, max) = match op {
                        b'*' => (0, None),
                        b'+' => (1, None),
                        b'?' => (0, Some(1)),
                        _ => self.interval()?,
                    };
                    self.repeat(atom, min, max)?;
                }
                if self.code.len() > MAX_CODE {
                    return Err(TOO_LARGE);
                }
            }
            if self.code.len() > MAX_CODE {
                return Err(TOO_LARGE);
            }
            if !self.take(b'|') {
                break;
            }
            let skip = self.code.len() - start + 1;
            self.budget = self.budget.checked_sub(skip).ok_or(TOO_LARGE)?;
            self.code.insert(start, Op::Fork(skip));
            jumps.push(self.code.len());
            self.code.push(Op::Jump(0));
        }
        for jump in jumps {
            self.code[jump] = Op::Jump(self.code.len() - jump - 1);
        }
        Ok(())
    }

    fn atom(&mut self, depth: usize) -> MatchResult<()> {
        let op = match self.next()? {
            b'(' => {
                self.groups += 1;
                let id = self.groups;
                self.code.push(Op::Open(id));
                self.expression(depth + 1)?;
                if !self.take(b')') {
                    return Err(INVALID);
                }
                if let Some(closed) = self.closed.get_mut(id) {
                    *closed = true;
                }
                Op::Close(id, false)
            }
            b'+' | b'?' | b'*' | b'{' => return Err(INVALID),
            byte @ (b'^' | b'$') => Op::Assert(byte),
            b'.' => Op::Byte(ByteSet([u64::MAX; 4])),
            b'[' => Op::Byte(self.bracket()?),
            b'\\' => match self.next()? {
                byte @ b'1'..=b'9' => {
                    let id = usize::from(byte - b'0');
                    if !self.closed[id] {
                        return Err("invalid back reference");
                    }
                    if self.variable_loop[id] {
                        return Err(
                            "unsupported backreference to a variable-length repeated group",
                        );
                    }
                    self.max_ref = self.max_ref.max(id);
                    Op::Reference(id)
                }
                byte @ (b'b' | b'B' | b'<' | b'>' | b'\x60' | b'\'') => Op::Assert(byte),
                byte @ (b'w' | b'W' | b's' | b'S') => {
                    let mut set = ByteSet::default();
                    for c in 0..=u8::MAX {
                        let yes = if byte.eq_ignore_ascii_case(&b'w') {
                            word(c)
                        } else {
                            space(c)
                        };
                        if yes == byte.is_ascii_lowercase() {
                            set.insert(c);
                        }
                    }
                    Op::Byte(set)
                }
                byte => Op::Byte(ByteSet::literal(byte, self.icase)),
            },
            byte => Op::Byte(ByteSet::literal(byte, self.icase)),
        };
        self.code.push(op);
        Ok(())
    }

    fn number(&mut self) -> MatchResult<Option<usize>> {
        let mut result = None;
        while let Some(&digit @ b'0'..=b'9') = self.pattern.first() {
            self.next()?;
            let n = 10 * result.unwrap_or(0) + usize::from(digit - b'0');
            if n > 32767 {
                return Err("invalid repetition count");
            }
            result = Some(n);
        }
        Ok(result)
    }

    fn interval(&mut self) -> MatchResult<(usize, Option<usize>)> {
        let first = self.number()?;
        let (min, max) = if self.take(b',') {
            (first.unwrap_or(0), self.number()?)
        } else {
            (first.ok_or(INVALID)?, first)
        };
        if !self.take(b'}') || max.is_some_and(|n| n < min) {
            return Err("invalid repetition interval");
        }
        Ok((min, max))
    }

    fn repeat(&mut self, start: usize, min: usize, max: Option<usize>) -> MatchResult<()> {
        let len = self.code.len() - start;
        if len == 0 {
            return Ok(());
        }
        let copies = max.unwrap_or(min.max(1));
        let size = copies * len + (copies - min) + usize::from(max.is_none());
        if start + size > MAX_CODE {
            return Err(TOO_LARGE);
        }
        self.budget = self.budget.checked_sub(size).ok_or(TOO_LARGE)?;
        let mut body = self.code.split_off(start);
        if max.is_none()
            && let Some(Op::Open(id)) = body.first()
            && let Some(variable) = self.variable_loop.get_mut(*id)
        {
            *variable |= body
                .iter()
                .any(|op| matches!(op, Op::Fork(_) | Op::Repeat(_) | Op::Reference(_)));
        }
        // pdfTeX retains the last nonempty capture when a group ends
        // in an optional iteration or an unbounded loop.
        if (max.is_none() || max == Some(min + 1))
            && let Some(Op::Close(_, retain)) = body.last_mut()
        {
            *retain = true;
        }
        for i in 0..min {
            self.append_copy(&body, i > 0 && max != Some(min + 1));
        }
        // Finite optional copies are nested as ((x? x)? x)? so a
        // shorter prefix cannot win before trying the longer branch.
        for remaining in (1..=copies - min).rev() {
            let skip = remaining * len + remaining - 1 + usize::from(max.is_none());
            self.code.push(Op::Fork(skip));
        }
        for i in min..copies {
            self.append_copy(&body, i > 0 && max != Some(min + 1));
        }
        if max.is_none() {
            self.code.push(Op::Repeat(len + 1));
        }
        Ok(())
    }

    fn append_copy(&mut self, body: &[Op], repeated: bool) {
        let start = self.code.len();
        self.code.extend_from_slice(body);
        if repeated {
            // A new outer iteration may capture empty nested groups even
            // when the previous iteration captured nonempty ones.
            let nested = &mut self.code[start..start + body.len() - 1];
            for op in nested {
                if let Op::Close(_, retain) = op {
                    *retain = false;
                }
            }
        }
    }

    fn bracket(&mut self) -> MatchResult<ByteSet> {
        let negated = self.take(b'^');
        let mut set = ByteSet::default();
        let mut first = true;
        while first || !self.take(b']') {
            if !first && self.pattern.starts_with(b"-") && !self.pattern.starts_with(b"-]") {
                return Err("invalid range");
            }
            first = false;
            let left = self.element()?;
            if self.pattern.starts_with(b"-") && !self.pattern.starts_with(b"-]") {
                self.next()?;
                let (Element::Byte(a), Element::Byte(b)) = (left, self.element()?) else {
                    return Err("invalid range");
                };
                let (a, b) = if self.icase {
                    (a.to_ascii_uppercase(), b.to_ascii_uppercase())
                } else {
                    (a, b)
                };
                if a > b {
                    return Err("invalid range");
                }
                for byte in a..=b {
                    set.insert(byte);
                }
            } else {
                match left {
                    Element::Byte(c) | Element::Equivalent(c) => set.insert(c),
                    Element::Class(name) => set.class(name)?,
                }
            }
        }
        if self.icase {
            for c in b'A'..=b'Z' {
                if set.contains(c) || set.contains(c.to_ascii_lowercase()) {
                    set.insert(c);
                    set.insert(c.to_ascii_lowercase());
                }
            }
        }
        if negated {
            set.0 = set.0.map(|bits| !bits);
        }
        Ok(set)
    }
}

enum Element<'a> {
    Byte(u8),
    Class(&'a [u8]),
    Equivalent(u8),
}

impl<'a> Parser<'a> {
    fn element(&mut self) -> MatchResult<Element<'a>> {
        let byte = self.next()?;
        let Some(&marker @ (b':' | b'.' | b'=')) = self.pattern.first() else {
            return Ok(Element::Byte(byte));
        };
        if byte != b'[' {
            return Ok(Element::Byte(byte));
        }
        self.next()?;
        let end = self
            .pattern
            .windows(2)
            .position(|pair| pair == [marker, b']'])
            .ok_or(INVALID)?;
        let name = &self.pattern[..end];
        self.pattern = &self.pattern[end + 2..];
        match (marker, name) {
            (b':', _) => Ok(Element::Class(name)),
            (b'.', &[c]) => Ok(Element::Byte(c)),
            (b'=', &[c]) => Ok(Element::Equivalent(c)),
            _ => Err("invalid collating element"),
        }
    }
}

fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == 11
}

#[derive(Clone, Copy, Default)]
struct ByteSet([u64; 4]);

impl ByteSet {
    fn literal(byte: u8, icase: bool) -> Self {
        let mut set = Self::default();
        set.insert(byte);
        if icase {
            set.insert(byte.to_ascii_uppercase());
            set.insert(byte.to_ascii_lowercase());
        }
        set
    }

    fn insert(&mut self, byte: u8) {
        self.0[usize::from(byte / 64)] |= 1 << (byte % 64);
    }

    fn contains(self, byte: u8) -> bool {
        self.0[usize::from(byte / 64)] & (1 << (byte % 64)) != 0
    }

    fn class(&mut self, name: &[u8]) -> MatchResult<()> {
        let predicate: fn(u8) -> bool = match name {
            b"alnum" => |c| c.is_ascii_alphanumeric(),
            b"alpha" => |c| c.is_ascii_alphabetic(),
            b"blank" => |c| c == b' ' || c == b'\t',
            b"cntrl" => |c| c.is_ascii_control(),
            b"digit" => |c| c.is_ascii_digit(),
            b"graph" => |c| c.is_ascii_graphic(),
            b"lower" => |c| c.is_ascii_lowercase(),
            b"print" => |c| c.is_ascii_graphic() || c == b' ',
            b"punct" => |c| c.is_ascii_punctuation(),
            b"space" => space,
            b"upper" => |c| c.is_ascii_uppercase(),
            b"xdigit" => |c| c.is_ascii_hexdigit(),
            _ => return Err("invalid character class"),
        };
        for byte in 0..=u8::MAX {
            if predicate(byte) {
                self.insert(byte);
            }
        }
        Ok(())
    }
}

fn assertion(kind: u8, subject: &[u8], pos: usize) -> bool {
    let before = pos > 0 && word(subject[pos - 1]);
    let after = subject.get(pos).is_some_and(|&c| word(c));
    match kind {
        b'^' | b'\x60' => pos == 0,
        b'$' | b'\'' => pos == subject.len(),
        b'<' => !before && after,
        b'>' => before && !after,
        b'b' => before != after,
        b'B' => before == after,
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Group {
    open: usize,
    last: Option<(usize, usize)>,
}

#[derive(Clone)]
struct Thread {
    pc: usize,
    start: usize,
    slots: Rc<Vec<Group>>,
    reference_offset: usize,
}

impl Parser<'_> {
    fn search(&self, subject: &[u8], count: usize) -> MatchResult<Option<Slots>> {
        let empty = Rc::new(vec![Group::default(); count]);
        let mut current = Vec::new();
        let mut next = Vec::new();
        let mut seen = vec![usize::MAX; self.code.len() + 1];
        let mut best: Option<(usize, usize, Rc<Vec<Group>>)> = None;
        let mut steps = 16_000_000usize;
        let mut copied_slots = 2_000_000usize;
        let first = self.code.iter().find(|op| !matches!(op, Op::Open(_)));
        for pos in 0..=subject.len() {
            if current.is_empty() {
                match first {
                    Some(Op::Assert(b'^' | b'\x60')) if pos > 0 => break,
                    Some(Op::Byte(set)) if !subject.get(pos).is_some_and(|&c| set.contains(c)) => {
                        continue;
                    }
                    _ => {}
                }
            }
            if best.is_none() {
                current.push(Thread {
                    pc: 0,
                    start: pos,
                    slots: Rc::clone(&empty),
                    reference_offset: 0,
                });
            }
            current.reverse();
            let mut histories = HashSet::new();
            while let Some(mut thread) = current.pop() {
                if best
                    .as_ref()
                    .is_some_and(|(start, _, _)| thread.start > *start)
                {
                    continue;
                }
                loop {
                    steps = steps.checked_sub(1).ok_or(TOO_COMPLEX)?;
                    let pc = thread.pc;
                    if self.max_ref == 0 {
                        if seen[pc] == pos {
                            break;
                        }
                        seen[pc] = pos;
                    } else {
                        // A backreference can distinguish otherwise identical threads.
                        if histories.len() >= 32768 {
                            return Err(TOO_COMPLEX);
                        }
                        steps = steps.checked_sub(self.max_ref).ok_or(TOO_COMPLEX)?;
                        let key = (
                            pc,
                            thread.reference_offset,
                            thread.slots[1..=self.max_ref].to_vec(),
                        );
                        if !histories.insert(key) {
                            break;
                        }
                    }
                    let Some(&op) = self.code.get(pc) else {
                        if best.as_ref().is_none_or(|(start, end, _)| {
                            thread.start < *start || (thread.start == *start && pos > *end)
                        }) {
                            best = Some((thread.start, pos, thread.slots));
                        }
                        break;
                    };
                    thread.pc += 1;
                    match op {
                        Op::Byte(set) => {
                            if subject.get(pos).is_some_and(|&c| set.contains(c)) {
                                next.push(thread);
                            }
                            break;
                        }
                        Op::Assert(kind) => {
                            if !assertion(kind, subject, pos) {
                                break;
                            }
                        }
                        Op::Open(id) | Op::Close(id, _) => {
                            if id < count {
                                if Rc::strong_count(&thread.slots) > 1 {
                                    copied_slots =
                                        copied_slots.checked_sub(count).ok_or(TOO_COMPLEX)?;
                                }
                                let slot = &mut Rc::make_mut(&mut thread.slots)[id];
                                if let Op::Close(_, retain) = op {
                                    if !retain
                                        || slot.open != pos
                                        || slot.last.is_none_or(|(_, end)| end != pos)
                                    {
                                        slot.last = Some((slot.open, pos));
                                    }
                                } else {
                                    slot.open = pos;
                                }
                            }
                        }
                        Op::Reference(id) => {
                            let Some((start, end)) = thread.slots[id].last else {
                                break;
                            };
                            let index = start + thread.reference_offset;
                            if index == end {
                                continue;
                            }
                            if let Some(&c) = subject.get(pos)
                                && (subject[index] == c
                                    || (self.icase && subject[index].eq_ignore_ascii_case(&c)))
                            {
                                if index + 1 < end {
                                    thread.reference_offset += 1;
                                    thread.pc = pc;
                                } else {
                                    thread.reference_offset = 0;
                                }
                                next.push(thread);
                            }
                            break;
                        }
                        Op::Fork(skip) => {
                            current.push(Thread {
                                pc: thread.pc + skip,
                                ..thread.clone()
                            });
                        }
                        Op::Jump(skip) => thread.pc += skip,
                        Op::Repeat(back) => {
                            current.push(thread.clone());
                            thread.pc -= back;
                        }
                    }
                }
            }
            if best.is_some() && next.is_empty() {
                break;
            }
            std::mem::swap(&mut current, &mut next);
        }
        Ok(best.map(|(start, end, slots)| {
            let mut slots: Slots = slots.iter().map(|group| group.last).collect();
            slots[0] = Some((start, end));
            slots
        }))
    }
}
