//! Bounded Perl-style regular expressions for BCF source-map steps.
//!
//! Source maps use a small Perl regular-expression surface for matching and
//! replacing field values. The supported grammar covers literals, character
//! classes, groups, alternation, anchors, common escapes and greedy or lazy
//! quantifiers. Unsupported constructs are rejected during BCF parsing.

const MAX_PATTERN_CHARS: usize = 65_536;
const MAX_CODE: usize = 100_000;
const MAX_REPEAT: usize = 1_000;
const STEP_LIMIT: usize = 1_000_000;

#[derive(Debug, Clone)]
pub(super) struct Regex {
    code: Vec<Inst>,
    groups: usize,
    guards: usize,
    case_insensitive: bool,
}

#[derive(Debug, Clone)]
enum Inst {
    Char(CharMatcher),
    Assert(Anchor),
    SaveStart(usize),
    SaveEnd(usize),
    Split(usize, usize),
    Jump(usize),
    SaveGuard(usize),
    CheckGuard(usize),
    Match,
}

#[derive(Debug, Clone)]
enum CharMatcher {
    Literal(char),
    Any,
    Class(CharClass),
}

#[derive(Debug, Clone)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

#[derive(Debug, Clone)]
enum ClassItem {
    Char(char),
    Range(char, char),
    Perl(PerlClass),
    Posix(String),
}

#[derive(Debug, Clone, Copy)]
enum PerlClass {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

#[derive(Debug, Clone, Copy)]
enum Anchor {
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
    TextEndBeforeNewline,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Debug, Clone)]
enum Node {
    Empty,
    Literal(char),
    Any,
    Class(CharClass),
    Assert(Anchor),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Group {
        index: Option<usize>,
        node: Box<Node>,
    },
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CaptureMatch {
    pub start: usize,
    pub end: usize,
    /// Capture spans for groups 1..=n in character offsets.
    pub captures: Vec<Option<(usize, usize)>>,
}

impl Regex {
    pub(super) fn compile(pattern: &str, case_insensitive: bool) -> Result<Self, String> {
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err("regular expression exceeds the pattern size limit".into());
        }
        let mut parser = Parser {
            pattern: pattern.chars().collect(),
            offset: 0,
            groups: 0,
        };
        let node = parser.alternation()?;
        if parser.offset != parser.pattern.len() {
            return Err(format!(
                "unexpected {:?} at pattern offset {}",
                parser.pattern[parser.offset], parser.offset
            ));
        }
        let mut compiler = Compiler {
            code: Vec::new(),
            guards: 0,
        };
        compiler.compile(&node)?;
        compiler.code.push(Inst::Match);
        Ok(Self {
            code: compiler.code,
            groups: parser.groups,
            guards: compiler.guards,
            case_insensitive,
        })
    }

    /// Search for the leftmost match at or after `start`, using character
    /// offsets. Returned spans are in character offsets too.
    pub(super) fn search_chars(
        &self,
        chars: &[char],
        start: usize,
    ) -> Result<Option<CaptureMatch>, String> {
        if start > chars.len() {
            return Ok(None);
        }
        let slots = 2 * (self.groups + 1);
        let mut steps = STEP_LIMIT;
        for at in start..=chars.len() {
            let mut state = VmState {
                pc: 0,
                pos: at,
                caps: vec![None; slots],
                guards: vec![usize::MAX; self.guards],
            };
            let mut stack = Vec::new();
            loop {
                if steps == 0 {
                    return Err("regular expression exceeded the match work limit".into());
                }
                steps -= 1;
                match &self.code[state.pc] {
                    Inst::Char(matcher) => {
                        let matched = state.pos < chars.len()
                            && matcher.matches(chars[state.pos], self.case_insensitive);
                        if matched {
                            state.pos += 1;
                            state.pc += 1;
                        } else if let Some(next) = stack.pop() {
                            state = next;
                        } else {
                            break;
                        }
                    }
                    Inst::Assert(anchor) => {
                        if anchor.matches(chars, state.pos) {
                            state.pc += 1;
                        } else if let Some(next) = stack.pop() {
                            state = next;
                        } else {
                            break;
                        }
                    }
                    Inst::SaveStart(slot) => {
                        state.caps[*slot] = Some(state.pos);
                        state.pc += 1;
                    }
                    Inst::SaveEnd(slot) => {
                        state.caps[*slot] = Some(state.pos);
                        state.pc += 1;
                    }
                    Inst::Split(preferred, alternate) => {
                        let mut other = state.clone();
                        other.pc = *alternate;
                        stack.push(other);
                        state.pc = *preferred;
                    }
                    Inst::Jump(target) => state.pc = *target,
                    Inst::SaveGuard(guard) => {
                        state.guards[*guard] = state.pos;
                        state.pc += 1;
                    }
                    Inst::CheckGuard(guard) => {
                        if state.pos == state.guards[*guard] {
                            if let Some(next) = stack.pop() {
                                state = next;
                            } else {
                                break;
                            }
                        } else {
                            state.pc += 1;
                        }
                    }
                    Inst::Match => {
                        let mut captures = vec![None; self.groups];
                        for (group, slot) in captures.iter_mut().enumerate() {
                            let index = group + 1;
                            let open = state.caps[2 * index];
                            let close = state.caps[2 * index + 1];
                            if let (Some(start), Some(end)) = (open, close) {
                                *slot = Some((start, end));
                            }
                        }
                        return Ok(Some(CaptureMatch {
                            start: at,
                            end: state.pos,
                            captures,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }

    pub(super) fn find(&self, subject: &str) -> Result<Option<CaptureMatch>, String> {
        self.search_chars(&subject.chars().collect::<Vec<_>>(), 0)
    }

    pub(super) fn replace_all(&self, subject: &str, replacement: &str) -> Result<String, String> {
        let chars: Vec<char> = subject.chars().collect();
        let mut output = String::new();
        let mut copy_from = 0usize;
        let mut search_from = 0usize;
        while search_from <= chars.len() {
            let Some(found) = self.search_chars(&chars, search_from)? else {
                break;
            };
            output.extend(&chars[copy_from..found.start]);
            output.push_str(&expand_replacement(
                replacement,
                &chars,
                &found,
                self.groups,
            ));
            if found.end > found.start {
                copy_from = found.end;
                search_from = found.end;
            } else {
                if found.start == chars.len() {
                    copy_from = chars.len();
                    break;
                }
                output.push(chars[found.start]);
                copy_from = found.start + 1;
                search_from = found.start + 1;
            }
        }
        if copy_from < chars.len() {
            output.extend(&chars[copy_from..]);
        }
        Ok(output)
    }
}

#[derive(Clone)]
struct VmState {
    pc: usize,
    pos: usize,
    caps: Vec<Option<usize>>,
    guards: Vec<usize>,
}

impl CharMatcher {
    fn matches(&self, ch: char, ci: bool) -> bool {
        match self {
            Self::Literal(expected) => chars_equal(*expected, ch, ci),
            Self::Any => true,
            Self::Class(class) => class.matches(ch, ci),
        }
    }
}

impl CharClass {
    fn matches(&self, ch: char, ci: bool) -> bool {
        let matched = self.items.iter().any(|item| item.matches(ch, ci));
        if self.negated { !matched } else { matched }
    }
}

impl ClassItem {
    fn matches(&self, ch: char, ci: bool) -> bool {
        match self {
            Self::Char(expected) => chars_equal(*expected, ch, ci),
            Self::Range(start, end) => {
                if starts_between(ch, *start, *end, ci) {
                    true
                } else if ci {
                    char_variants(ch)
                        .iter()
                        .any(|variant| starts_between(*variant, *start, *end, false))
                } else {
                    false
                }
            }
            Self::Perl(class) => match class {
                PerlClass::Digit => ch.is_numeric(),
                PerlClass::NotDigit => !ch.is_numeric(),
                PerlClass::Word => is_word(ch),
                PerlClass::NotWord => !is_word(ch),
                PerlClass::Space => ch.is_whitespace(),
                PerlClass::NotSpace => !ch.is_whitespace(),
            },
            Self::Posix(name) => posix_matches(name, ch),
        }
    }
}

fn starts_between(ch: char, start: char, end: char, ci: bool) -> bool {
    if !ci {
        return start <= ch && ch <= end;
    }
    let folded = ch.to_lowercase().next().unwrap_or(ch);
    let start_folded = start.to_lowercase().next().unwrap_or(start);
    let end_folded = end.to_lowercase().next().unwrap_or(end);
    (start_folded <= folded && folded <= end_folded) || (start <= ch && ch <= end)
}

fn chars_equal(left: char, right: char, ci: bool) -> bool {
    if left == right {
        return true;
    }
    if !ci {
        return false;
    }
    left.eq_ignore_ascii_case(&right)
        || left.to_lowercase().eq(right.to_lowercase())
        || left.to_uppercase().eq(right.to_uppercase())
}

fn char_variants(ch: char) -> [char; 3] {
    let lower = ch.to_lowercase().next().unwrap_or(ch);
    let upper = ch.to_uppercase().next().unwrap_or(ch);
    [ch, lower, upper]
}

fn is_word(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn posix_matches(name: &str, ch: char) -> bool {
    match name {
        "alnum" => ch.is_alphanumeric(),
        "alpha" => ch.is_alphabetic(),
        "ascii" => ch.is_ascii(),
        "blank" => ch == ' ' || ch == '\t',
        "cntrl" => ch.is_control(),
        "digit" => ch.is_ascii_digit(),
        "graph" => !ch.is_whitespace() && !ch.is_control(),
        "lower" => ch.is_lowercase(),
        "print" => !ch.is_control(),
        "punct" => ch.is_ascii_punctuation(),
        "space" => ch.is_whitespace(),
        "upper" => ch.is_uppercase(),
        "word" => is_word(ch),
        "xdigit" => ch.is_ascii_hexdigit(),
        _ => false,
    }
}

impl Anchor {
    fn matches(self, chars: &[char], pos: usize) -> bool {
        let before_word = pos > 0 && is_word(chars[pos - 1]);
        let after_word = pos < chars.len() && is_word(chars[pos]);
        match self {
            Self::LineStart => pos == 0 || chars[pos - 1] == '\n',
            Self::LineEnd => pos == chars.len() || chars[pos] == '\n',
            Self::TextStart => pos == 0,
            Self::TextEnd => pos == chars.len(),
            Self::TextEndBeforeNewline => {
                pos == chars.len() || (pos + 1 == chars.len() && chars[pos] == '\n')
            }
            Self::WordBoundary => before_word != after_word,
            Self::NotWordBoundary => before_word == after_word,
        }
    }
}

struct Parser {
    pattern: Vec<char>,
    offset: usize,
    groups: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.pattern.get(self.offset).copied()
    }

    fn next(&mut self, message: &str) -> Result<char, String> {
        let Some(ch) = self.peek() else {
            return Err(message.into());
        };
        self.offset += 1;
        Ok(ch)
    }

    fn take(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn alternation(&mut self) -> Result<Node, String> {
        let mut branches = vec![self.sequence()?];
        while self.take('|') {
            branches.push(self.sequence()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn sequence(&mut self) -> Result<Node, String> {
        let mut nodes = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let atom = self.atom()?;
            let node = self.quantifier(atom)?;
            nodes.push(node);
        }
        match nodes.len() {
            0 => Ok(Node::Empty),
            1 => Ok(nodes.pop().unwrap()),
            _ => Ok(Node::Concat(nodes)),
        }
    }

    fn atom(&mut self) -> Result<Node, String> {
        let ch = self.next("unexpected end of regular expression")?;
        match ch {
            '(' => self.group(),
            '[' => Ok(Node::Class(self.class()?)),
            '.' => Ok(Node::Any),
            '^' => Ok(Node::Assert(Anchor::LineStart)),
            '$' => Ok(Node::Assert(Anchor::LineEnd)),
            '\\' => self.escape(),
            '*' | '+' | '?' => Err(format!("nothing to repeat before {ch:?}")),
            ')' => Err("unmatched ')'".into()),
            other => Ok(Node::Literal(other)),
        }
    }

    fn group(&mut self) -> Result<Node, String> {
        if self.take('?') {
            if self.take(':') {
                let node = self.alternation()?;
                if !self.take(')') {
                    return Err("unterminated non-capturing group".into());
                }
                return Ok(Node::Group {
                    index: None,
                    node: Box::new(node),
                });
            }
            return Err("unsupported regular-expression group extension".into());
        }
        self.groups += 1;
        if self.groups > 99 {
            return Err("too many capture groups".into());
        }
        let index = self.groups;
        let node = self.alternation()?;
        if !self.take(')') {
            return Err("unterminated capture group".into());
        }
        Ok(Node::Group {
            index: Some(index),
            node: Box::new(node),
        })
    }

    fn escape(&mut self) -> Result<Node, String> {
        let ch = self.next("unexpected end of escape sequence")?;
        Ok(match ch {
            'A' => Node::Assert(Anchor::TextStart),
            'z' => Node::Assert(Anchor::TextEnd),
            'Z' => Node::Assert(Anchor::TextEndBeforeNewline),
            'b' => Node::Assert(Anchor::WordBoundary),
            'B' => Node::Assert(Anchor::NotWordBoundary),
            'd' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::Digit)],
            }),
            'D' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::NotDigit)],
            }),
            'w' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::Word)],
            }),
            'W' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::NotWord)],
            }),
            's' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::Space)],
            }),
            'S' => Node::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Perl(PerlClass::NotSpace)],
            }),
            'n' => Node::Literal('\n'),
            'r' => Node::Literal('\r'),
            't' => Node::Literal('\t'),
            'f' => Node::Literal('\x0c'),
            'v' => Node::Literal('\x0b'),
            'a' => Node::Literal('\x07'),
            'e' => Node::Literal('\x1b'),
            'x' => Node::Literal(self.hex_escape()?),
            '0'..='9' => {
                return Err("regular-expression backreferences are unsupported".into());
            }
            'Q' | 'E' | 'p' | 'P' | 'k' | 'g' => {
                return Err(format!("unsupported regular-expression escape \\{ch}"));
            }
            other => Node::Literal(other),
        })
    }

    fn hex_escape(&mut self) -> Result<char, String> {
        if self.take('{') {
            let mut digits = String::new();
            while let Some(ch) = self.peek() {
                if ch == '}' {
                    break;
                }
                if !ch.is_ascii_hexdigit() {
                    return Err("invalid hexadecimal escape".into());
                }
                digits.push(ch);
                self.offset += 1;
            }
            if digits.is_empty() || !self.take('}') {
                return Err("unterminated hexadecimal escape".into());
            }
            let code =
                u32::from_str_radix(&digits, 16).map_err(|_| "invalid hexadecimal escape")?;
            return char::from_u32(code).ok_or_else(|| "invalid Unicode escape".into());
        }
        let mut digits = String::new();
        for _ in 0..2 {
            match self.peek() {
                Some(ch) if ch.is_ascii_hexdigit() => {
                    digits.push(ch);
                    self.offset += 1;
                }
                _ => break,
            }
        }
        if digits.is_empty() {
            return Err("invalid hexadecimal escape".into());
        }
        let code = u32::from_str_radix(&digits, 16).map_err(|_| "invalid hexadecimal escape")?;
        char::from_u32(code).ok_or_else(|| "invalid Unicode escape".into())
    }

    fn class(&mut self) -> Result<CharClass, String> {
        let negated = self.take('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(ch) = self.peek() else {
                return Err("unterminated character class".into());
            };
            if ch == ']' && !first {
                self.offset += 1;
                break;
            }
            first = false;
            let item = self.class_atom()?;
            if self.peek() == Some('-') && self.pattern.get(self.offset + 1) != Some(&']') {
                self.offset += 1;
                let right = self.class_atom()?;
                let (ClassItem::Char(start), ClassItem::Char(end)) = (item, right) else {
                    return Err("character class range needs literal endpoints".into());
                };
                if start > end {
                    return Err("character class range is out of order".into());
                }
                items.push(ClassItem::Range(start, end));
            } else {
                items.push(item);
            }
        }
        Ok(CharClass { negated, items })
    }

    fn class_atom(&mut self) -> Result<ClassItem, String> {
        let ch = self.next("unterminated character class")?;
        if ch == '\\' {
            let escaped = self.next("unexpected end of character class escape")?;
            return Ok(match escaped {
                'd' => ClassItem::Perl(PerlClass::Digit),
                'D' => ClassItem::Perl(PerlClass::NotDigit),
                'w' => ClassItem::Perl(PerlClass::Word),
                'W' => ClassItem::Perl(PerlClass::NotWord),
                's' => ClassItem::Perl(PerlClass::Space),
                'S' => ClassItem::Perl(PerlClass::NotSpace),
                'n' => ClassItem::Char('\n'),
                'r' => ClassItem::Char('\r'),
                't' => ClassItem::Char('\t'),
                'f' => ClassItem::Char('\x0c'),
                'v' => ClassItem::Char('\x0b'),
                'a' => ClassItem::Char('\x07'),
                'e' => ClassItem::Char('\x1b'),
                'x' => ClassItem::Char(self.hex_escape()?),
                'b' => ClassItem::Char('\x08'),
                other => ClassItem::Char(other),
            });
        }
        if ch == '[' && self.take(':') {
            let mut name = String::new();
            loop {
                let next = self.next("unterminated POSIX character class")?;
                if next == ':' && self.take(']') {
                    break;
                }
                name.push(next);
            }
            if !matches!(
                name.as_str(),
                "alnum"
                    | "alpha"
                    | "ascii"
                    | "blank"
                    | "cntrl"
                    | "digit"
                    | "graph"
                    | "lower"
                    | "print"
                    | "punct"
                    | "space"
                    | "upper"
                    | "word"
                    | "xdigit"
            ) {
                return Err(format!("unsupported POSIX character class {name:?}"));
            }
            return Ok(ClassItem::Posix(name));
        }
        Ok(ClassItem::Char(ch))
    }

    fn quantifier(&mut self, atom: Node) -> Result<Node, String> {
        let Some(ch) = self.peek() else {
            return Ok(atom);
        };
        let (min, max) = match ch {
            '*' => {
                self.offset += 1;
                (0, None)
            }
            '+' => {
                self.offset += 1;
                (1, None)
            }
            '?' => {
                self.offset += 1;
                (0, Some(1))
            }
            '{' => {
                let saved = self.offset;
                match self.interval() {
                    Ok(bounds) => bounds,
                    Err(message) => {
                        if saved == self.offset {
                            return Ok(atom);
                        }
                        return Err(message);
                    }
                }
            }
            _ => return Ok(atom),
        };
        let lazy = self.take('?');
        if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
            return Err("multiple repetition operators on one atom".into());
        }
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            lazy,
        })
    }

    fn interval(&mut self) -> Result<(usize, Option<usize>), String> {
        debug_assert_eq!(self.peek(), Some('{'));
        let saved = self.offset;
        self.offset += 1;
        let min = self.number();
        if min.is_none() {
            self.offset = saved;
            return Err("not a repetition interval".into());
        }
        let min = min.unwrap();
        let max = if self.take(',') {
            self.number()
        } else {
            Some(min)
        };
        if !self.take('}') {
            self.offset = saved;
            return Err("not a repetition interval".into());
        }
        if min > MAX_REPEAT || max.is_some_and(|max| max > MAX_REPEAT || max < min) {
            return Err("repetition interval is out of range".into());
        }
        Ok((min, max))
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.offset;
        let mut value = 0usize;
        while let Some(ch) = self.peek() {
            if !ch.is_ascii_digit() {
                break;
            }
            self.offset += 1;
            value = value
                .saturating_mul(10)
                .saturating_add(ch as usize - '0' as usize);
        }
        (self.offset > start).then_some(value)
    }
}

struct Compiler {
    code: Vec<Inst>,
    guards: usize,
}

impl Compiler {
    fn push(&mut self, inst: Inst) -> Result<usize, String> {
        if self.code.len() >= MAX_CODE {
            return Err("regular expression exceeds the compiled size limit".into());
        }
        let index = self.code.len();
        self.code.push(inst);
        Ok(index)
    }

    fn compile(&mut self, node: &Node) -> Result<(), String> {
        match node {
            Node::Empty => Ok(()),
            Node::Literal(ch) => {
                self.push(Inst::Char(CharMatcher::Literal(*ch)))?;
                Ok(())
            }
            Node::Any => {
                self.push(Inst::Char(CharMatcher::Any))?;
                Ok(())
            }
            Node::Class(class) => {
                self.push(Inst::Char(CharMatcher::Class(class.clone())))?;
                Ok(())
            }
            Node::Assert(anchor) => {
                self.push(Inst::Assert(*anchor))?;
                Ok(())
            }
            Node::Concat(nodes) => {
                for node in nodes {
                    self.compile(node)?;
                }
                Ok(())
            }
            Node::Alt(branches) => {
                let mut jumps = Vec::new();
                for (index, branch) in branches.iter().enumerate() {
                    if index + 1 == branches.len() {
                        self.compile(branch)?;
                    } else {
                        let split = self.push(Inst::Split(0, 0))?;
                        let start = self.code.len();
                        self.compile(branch)?;
                        let jump = self.push(Inst::Jump(0))?;
                        let next = self.code.len();
                        self.code[split] = Inst::Split(start, next);
                        jumps.push(jump);
                    }
                }
                let end = self.code.len();
                for jump in jumps {
                    self.code[jump] = Inst::Jump(end);
                }
                Ok(())
            }
            Node::Group { index, node } => {
                if let Some(group) = index {
                    self.push(Inst::SaveStart(2 * group))?;
                    self.compile(node)?;
                    self.push(Inst::SaveEnd(2 * group + 1))?;
                } else {
                    self.compile(node)?;
                }
                Ok(())
            }
            Node::Repeat {
                node,
                min,
                max,
                lazy,
            } => self.repeat(node, *min, *max, *lazy),
        }
    }

    fn repeat(
        &mut self,
        node: &Node,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    ) -> Result<(), String> {
        for _ in 0..min {
            self.compile(node)?;
        }
        match max {
            Some(max) => {
                for _ in min..max {
                    let split = self.push(Inst::Split(0, 0))?;
                    let body = self.code.len();
                    self.compile(node)?;
                    let end = self.code.len();
                    self.code[split] = if lazy {
                        Inst::Split(end, body)
                    } else {
                        Inst::Split(body, end)
                    };
                }
                Ok(())
            }
            None => {
                let guard = self.guards;
                self.guards += 1;
                let split = self.push(Inst::Split(0, 0))?;
                let body = self.code.len();
                self.push(Inst::SaveGuard(guard))?;
                self.compile(node)?;
                self.push(Inst::CheckGuard(guard))?;
                self.push(Inst::Jump(split))?;
                let end = self.code.len();
                self.code[split] = if lazy {
                    Inst::Split(end, body)
                } else {
                    Inst::Split(body, end)
                };
                Ok(())
            }
        }
    }
}

fn expand_replacement(
    replacement: &str,
    chars: &[char],
    found: &CaptureMatch,
    groups: usize,
) -> String {
    let mut output = String::new();
    let mut case = CaseMode::Normal;
    let mut pending_next: Option<CaseNext> = None;
    let replacement: Vec<char> = replacement.chars().collect();
    let mut index = 0usize;
    while index < replacement.len() {
        let ch = replacement[index];
        if ch == '$' {
            if let Some((ref_index, consumed)) = capture_reference(&replacement[index..], groups) {
                let value = if ref_index == 0 {
                    chars[found.start..found.end].iter().collect::<String>()
                } else if let Some(Some((start, end))) = found.captures.get(ref_index - 1) {
                    chars[*start..*end].iter().collect::<String>()
                } else {
                    String::new()
                };
                let (text, new_case, new_pending) = transform_value(value, case, pending_next);
                output.push_str(&text);
                case = new_case;
                pending_next = new_pending;
                index += consumed;
                continue;
            }
            let (text, new_case, new_pending) = transform_value("$".to_owned(), case, pending_next);
            output.push_str(&text);
            case = new_case;
            pending_next = new_pending;
            index += 1;
            continue;
        }
        if ch == '\\' {
            index += 1;
            if index >= replacement.len() {
                output.push('\\');
                break;
            }
            let escaped = replacement[index];
            index += 1;
            match escaped {
                'L' => case = CaseMode::Lower,
                'U' => case = CaseMode::Upper,
                'E' => {
                    case = CaseMode::Normal;
                    pending_next = None;
                }
                'l' => pending_next = Some(CaseNext::Lower),
                'u' => pending_next = Some(CaseNext::Upper),
                'n' => {
                    let (text, new_case, new_pending) =
                        transform_value("\n".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                'r' => {
                    let (text, new_case, new_pending) =
                        transform_value("\r".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                't' => {
                    let (text, new_case, new_pending) =
                        transform_value("\t".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                'f' => {
                    let (text, new_case, new_pending) =
                        transform_value("\u{000c}".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                'a' => {
                    let (text, new_case, new_pending) =
                        transform_value("\u{0007}".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                'e' => {
                    let (text, new_case, new_pending) =
                        transform_value("\u{001b}".to_owned(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                'x' => {
                    let (value, consumed) = replacement_hex(&replacement[index..]);
                    index += consumed;
                    let (text, new_case, new_pending) = transform_value(value, case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
                other => {
                    let (text, new_case, new_pending) =
                        transform_value(other.to_string(), case, pending_next);
                    output.push_str(&text);
                    case = new_case;
                    pending_next = new_pending;
                }
            }
            continue;
        }
        let (text, new_case, new_pending) = transform_value(ch.to_string(), case, pending_next);
        output.push_str(&text);
        case = new_case;
        pending_next = new_pending;
        index += 1;
    }
    output
}

#[derive(Clone, Copy)]
enum CaseMode {
    Normal,
    Lower,
    Upper,
}

#[derive(Clone, Copy)]
enum CaseNext {
    Lower,
    Upper,
}

fn transform_value(
    text: String,
    case: CaseMode,
    pending: Option<CaseNext>,
) -> (String, CaseMode, Option<CaseNext>) {
    let mut text = text;
    let mut pending = pending;
    if let Some(next) = pending.take() {
        text = match next {
            CaseNext::Lower => lowercase_first(&text),
            CaseNext::Upper => uppercase_first(&text),
        };
    }
    (apply_case(&text, case), case, pending)
}

fn apply_case(text: &str, case: CaseMode) -> String {
    match case {
        CaseMode::Normal => text.to_owned(),
        CaseMode::Lower => text.to_lowercase(),
        CaseMode::Upper => text.to_uppercase(),
    }
}

fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => {
            let mut out = first.to_lowercase().collect::<String>();
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

fn uppercase_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => {
            let mut out = first.to_uppercase().collect::<String>();
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

fn capture_reference(chars: &[char], groups: usize) -> Option<(usize, usize)> {
    debug_assert_eq!(chars.first(), Some(&'$'));
    let mut index = 1usize;
    let braced = chars.get(index) == Some(&'{');
    if braced {
        index += 1;
    }
    let start = index;
    let mut number = 0usize;
    while let Some(ch) = chars.get(index) {
        if !ch.is_ascii_digit() {
            break;
        }
        number = number
            .saturating_mul(10)
            .saturating_add(*ch as usize - '0' as usize);
        index += 1;
    }
    if index == start {
        if chars.get(1) == Some(&'&') {
            return Some((0, 2));
        }
        return None;
    }
    if braced {
        if chars.get(index) != Some(&'}') {
            return None;
        }
        index += 1;
    }
    if number <= groups {
        return Some((number, index));
    }
    // Perl treats an unavailable multi-digit capture as the first digit plus
    // the remaining literal digits when possible.
    let digits = &chars[start..index];
    if !braced && digits.len() > 1 && limit_for_digit(digits[0]) <= groups && digits[0] != '0' {
        return Some((limit_for_digit(digits[0]), 2));
    }
    if number == 0 {
        return Some((0, index));
    }
    Some((usize::MAX, index))
}

fn limit_for_digit(ch: char) -> usize {
    ch.to_digit(10).unwrap_or(0) as usize
}

fn replacement_hex(chars: &[char]) -> (String, usize) {
    if chars.first() == Some(&'{') {
        let mut digits = String::new();
        let mut index = 1usize;
        while let Some(ch) = chars.get(index) {
            if *ch == '}' {
                index += 1;
                break;
            }
            if !ch.is_ascii_hexdigit() {
                break;
            }
            digits.push(*ch);
            index += 1;
        }
        if !digits.is_empty()
            && let Ok(code) = u32::from_str_radix(&digits, 16)
            && let Some(ch) = char::from_u32(code)
        {
            return (ch.to_string(), index);
        }
        return (String::new(), 0);
    }
    let mut digits = String::new();
    let mut index = 0usize;
    while index < chars.len() && index < 2 && chars[index].is_ascii_hexdigit() {
        digits.push(chars[index]);
        index += 1;
    }
    if digits.is_empty() {
        return (String::new(), 0);
    }
    match u32::from_str_radix(&digits, 16)
        .ok()
        .and_then(char::from_u32)
    {
        Some(ch) => (ch.to_string(), index),
        None => (String::new(), index),
    }
}

/// Matches Perl's single-digit `$1` replacement inside `fieldvalue`.
pub(super) fn expand_field_captures(value: &str, captures: &[String]) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut output = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '$'
            && (index == 0 || chars[index - 1] != '\\')
            && let Some(digit @ '1'..='9') = chars.get(index + 1).copied()
        {
            let wanted = digit as usize - '0' as usize;
            if let Some(capture) = captures.get(wanted - 1) {
                output.push_str(capture);
            }
            index += 2;
            continue;
        }
        output.push(chars[index]);
        index += 1;
    }
    output
}

pub(super) fn split_fixed_list(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut values: Vec<String> = raw.split(',').map(|part| part.trim().to_owned()).collect();
    while values.last().is_some_and(String::is_empty) {
        values.pop();
    }
    values
}

pub(super) fn fixed_equal(left: &str, right: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.to_lowercase() == right.to_lowercase()
    } else {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace(pattern: &str, replacement: &str, subject: &str) -> String {
        let regex = Regex::compile(pattern, false).unwrap();
        regex.replace_all(subject, replacement).unwrap()
    }

    fn find(pattern: &str, subject: &str) -> Option<CaptureMatch> {
        let regex = Regex::compile(pattern, false).unwrap();
        regex.find(subject).unwrap()
    }

    #[test]
    fn literal_spaces_anchors_and_global_replacements() {
        assert_eq!(
            replace("Journal of Tests", "J. Test.", "Journal of Tests"),
            "J. Test."
        );
        assert_eq!(replace("foo", "bar", "foo foo"), "bar bar");
        assert_eq!(replace("^A", "An", "A Title"), "An Title");
        assert_eq!(replace("^A", "An", "B A Title"), "B A Title");
        assert_eq!(replace("x*", "Y", "ab"), "YaYbY");
    }

    #[test]
    fn captures_groups_and_alternation() {
        assert_eq!(
            replace("^(.+), (.+)$", "$2 $1", "Author, Alice"),
            "Alice Author"
        );
        assert_eq!(replace("(a|b)+", "[$0:$1]", "abba"), "[abba:a]");
        let found = find(r"\A(\d+)\s*-\s*(\w+)", "12 - abc").unwrap();
        assert_eq!(found.start, 0);
        let chars: Vec<char> = "12 - abc".chars().collect();
        let captured = |span: Option<(usize, usize)>| {
            span.map(|(start, end)| chars[start..end].iter().collect::<String>())
                .unwrap_or_default()
        };
        assert_eq!(
            found
                .captures
                .iter()
                .copied()
                .map(captured)
                .collect::<Vec<_>>(),
            ["12", "abc"]
        );
    }

    #[test]
    fn classes_escapes_and_lazy_quantifiers() {
        let regex = Regex::compile(r"\A(\d+?)-([[:alpha:]]+)$", false).unwrap();
        let found = regex.find("123-abc").unwrap().unwrap();
        assert_eq!(found.captures[0], Some((0, 3)));
        assert_eq!(found.captures[1], Some((4, 7)));
        let lazy = Regex::compile("(a+?)(a)", false).unwrap();
        let found = lazy.find("aaa").unwrap().unwrap();
        assert_eq!(found.end, 2);
        assert_eq!(found.captures[0], Some((0, 1)));
        assert_eq!(found.captures[1], Some((1, 2)));
        assert_eq!(replace(r"\s+", " ", "A   B\tC"), "A B C");
    }

    #[test]
    fn case_insensitive_matching_and_replacement_case_controls() {
        let regex = Regex::compile("foo", true).unwrap();
        assert_eq!(regex.replace_all("FOO foo", "bar").unwrap(), "bar bar");
        assert_eq!(replace(r"\A\d*(.+)", r"\L$1", "12ABC"), "abc");
        assert_eq!(replace(r"(\w+)", r"\u$1", "hello"), "Hello");
        assert_eq!(replace("a", r"\x20b", "a"), " b");
    }

    #[test]
    fn unsupported_expressions_are_rejected() {
        for pattern in [r"(?=foo)", r"(?i:foo)", r"\1", r"\Qx\E", "[z-a]", "("] {
            assert!(
                Regex::compile(pattern, false).is_err(),
                "{pattern:?} should be rejected"
            );
        }
    }

    #[test]
    fn field_capture_expansion_and_fixed_lists() {
        let captures = vec!["Smith".to_owned(), "2020".to_owned()];
        assert_eq!(
            expand_field_captures("Author $1 ($2), $3", &captures),
            "Author Smith (2020), "
        );
        assert_eq!(expand_field_captures(r"\$1 $1", &captures), r"\$1 Smith");
        assert_eq!(split_fixed_list("a, b ,c"), ["a", "b", "c"]);
        assert!(fixed_equal("Str", "str", true));
        assert!(!fixed_equal("Str", "str", false));
    }
}
