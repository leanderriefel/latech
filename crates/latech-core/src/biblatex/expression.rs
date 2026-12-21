//! Bounded Perl-style regular expressions for BCF source-map steps.
//!
//! Source maps use Perl regular expressions for matching and replacing field
//! values. The supported grammar covers literals, character classes, groups,
//! alternation, anchors, common escapes, greedy or lazy quantifiers, lookaround
//! assertions, backreferences, named captures, inline modifiers, atomic groups,
//! possessive quantifiers and Unicode general-category classes. Unsupported
//! constructs are rejected during BCF parsing.

use std::collections::HashMap;

use super::unicode::Property;

const MAX_PATTERN_CHARS: usize = 65_536;
const MAX_CODE: usize = 100_000;
const MAX_REPEAT: usize = 1_000;
const STEP_LIMIT: usize = 1_000_000;
const MAX_LOOKBEHIND: usize = 255;
const MAX_ASSERT_DEPTH: usize = 64;
const MAX_GROUPS: usize = 99;

#[derive(Debug, Clone)]
pub(super) struct Regex {
    code: Vec<Inst>,
    groups: usize,
    guards: usize,
    names: HashMap<String, usize>,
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
    Backref {
        group: usize,
        case_insensitive: bool,
    },
    Look {
        body: usize,
        end: usize,
        kind: LookKind,
        min: usize,
        max: usize,
    },
    Return,
    Match,
}

#[derive(Debug, Clone)]
enum CharMatcher {
    Literal {
        ch: char,
        case_insensitive: bool,
    },
    Any {
        dotall: bool,
    },
    Class {
        class: CharClass,
        case_insensitive: bool,
    },
    Unicode {
        property: Property,
        negated: bool,
        case_insensitive: bool,
    },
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
    Unicode { property: Property, negated: bool },
}

#[derive(Debug, Clone, Copy)]
enum PerlClass {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
    Horizontal,
    NotHorizontal,
    Vertical,
    NotVertical,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LookKind {
    AheadPositive,
    AheadNegative,
    BehindPositive,
    BehindNegative,
    Atomic,
}

#[derive(Debug, Clone, Copy)]
struct Flags {
    case_insensitive: bool,
    multiline: bool,
    dotall: bool,
    extended: bool,
}

impl Flags {
    fn initial(case_insensitive: bool) -> Self {
        Self {
            case_insensitive,
            multiline: false,
            dotall: false,
            extended: false,
        }
    }
}

#[derive(Debug, Clone)]
enum Node {
    Empty,
    Literal {
        ch: char,
        case_insensitive: bool,
    },
    Any {
        dotall: bool,
    },
    Class {
        class: CharClass,
        case_insensitive: bool,
    },
    Unicode {
        property: Property,
        negated: bool,
        case_insensitive: bool,
    },
    Assert(Anchor),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Group {
        index: Option<usize>,
        node: Box<Node>,
    },
    Backref {
        group: usize,
        case_insensitive: bool,
    },
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
    Look {
        kind: LookKind,
        node: Box<Node>,
    },
    Atomic(Box<Node>),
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
            flags: Flags::initial(case_insensitive),
            names: HashMap::new(),
        };
        let node = parser.alternation()?;
        parser.skip_ignored();
        if parser.offset != parser.pattern.len() {
            return Err(format!(
                "unexpected {:?} at pattern offset {}",
                parser.pattern[parser.offset], parser.offset
            ));
        }
        let mut compiler = Compiler {
            code: Vec::new(),
            guards: 0,
            groups: parser.groups,
        };
        compiler.compile(&node)?;
        compiler.code.push(Inst::Match);
        Ok(Self {
            code: compiler.code,
            groups: parser.groups,
            guards: compiler.guards,
            names: parser.names,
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
            let state = VmState {
                pc: 0,
                pos: at,
                caps: vec![None; slots],
                guards: vec![usize::MAX; self.guards],
            };
            let Some(final_state) = self.run_vm(chars, state, Vec::new(), None, &mut steps, 0)?
            else {
                continue;
            };
            if !matches!(self.code[final_state.pc], Inst::Match) {
                return Err("internal regular expression execution error".into());
            }
            let mut captures = vec![None; self.groups];
            for (group, slot) in captures.iter_mut().enumerate() {
                let index = group + 1;
                let open = final_state.caps[2 * index];
                let close = final_state.caps[2 * index + 1];
                if let (Some(start), Some(end)) = (open, close) {
                    *slot = Some((start, end));
                }
            }
            return Ok(Some(CaptureMatch {
                start: at,
                end: final_state.pos,
                captures,
            }));
        }
        Ok(None)
    }

    fn run_vm(
        &self,
        chars: &[char],
        mut state: VmState,
        mut stack: Vec<VmState>,
        required_end: Option<usize>,
        steps: &mut usize,
        depth: usize,
    ) -> Result<Option<VmState>, String> {
        if depth > MAX_ASSERT_DEPTH {
            return Err("regular expression assertion nesting limit exceeded".into());
        }
        loop {
            if *steps == 0 {
                return Err("regular expression exceeded the match work limit".into());
            }
            *steps -= 1;
            match &self.code[state.pc] {
                Inst::Char(matcher) => {
                    let matched = state.pos < chars.len() && matcher.matches(chars[state.pos]);
                    if matched {
                        state.pos += 1;
                        state.pc += 1;
                    } else if !backtrack(&mut stack, &mut state) {
                        return Ok(None);
                    }
                }
                Inst::Assert(anchor) => {
                    if anchor.matches(chars, state.pos) {
                        state.pc += 1;
                    } else if !backtrack(&mut stack, &mut state) {
                        return Ok(None);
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
                        if !backtrack(&mut stack, &mut state) {
                            return Ok(None);
                        }
                    } else {
                        state.pc += 1;
                    }
                }
                Inst::Backref {
                    group,
                    case_insensitive,
                } => {
                    let group = *group;
                    let case_insensitive = *case_insensitive;
                    if let Some(length) = self.match_backref(chars, &state, group, case_insensitive)
                    {
                        state.pos += length;
                        state.pc += 1;
                    } else if !backtrack(&mut stack, &mut state) {
                        return Ok(None);
                    }
                }
                Inst::Look {
                    body,
                    end,
                    kind,
                    min,
                    max,
                } => {
                    let body = *body;
                    let end = *end;
                    let kind = *kind;
                    let min = *min;
                    let max = *max;
                    let mut sub = state.clone();
                    sub.pc = body;
                    match kind {
                        LookKind::AheadPositive | LookKind::Atomic => {
                            let found =
                                self.run_vm(chars, sub, Vec::new(), None, steps, depth + 1)?;
                            if let Some(found) = found {
                                state.caps = found.caps;
                                state.guards = found.guards;
                                if kind == LookKind::Atomic {
                                    state.pos = found.pos;
                                }
                                state.pc = end;
                            } else if !backtrack(&mut stack, &mut state) {
                                return Ok(None);
                            }
                        }
                        LookKind::AheadNegative => {
                            let found =
                                self.run_vm(chars, sub, Vec::new(), None, steps, depth + 1)?;
                            if found.is_some() {
                                if !backtrack(&mut stack, &mut state) {
                                    return Ok(None);
                                }
                            } else {
                                state.pc = end;
                            }
                        }
                        LookKind::BehindPositive | LookKind::BehindNegative => {
                            let target = state.pos;
                            let max_start = target.saturating_sub(max);
                            let min_start = target.saturating_sub(min);
                            let mut found = None;
                            for start in max_start..=min_start.min(target) {
                                let mut candidate = state.clone();
                                candidate.pc = body;
                                candidate.pos = start;
                                if let Some(ok) = self.run_vm(
                                    chars,
                                    candidate,
                                    Vec::new(),
                                    Some(target),
                                    steps,
                                    depth + 1,
                                )? {
                                    found = Some(ok);
                                    break;
                                }
                            }
                            match kind {
                                LookKind::BehindPositive => {
                                    if let Some(ok) = found {
                                        state.caps = ok.caps;
                                        state.guards = ok.guards;
                                        state.pc = end;
                                    } else if !backtrack(&mut stack, &mut state) {
                                        return Ok(None);
                                    }
                                }
                                LookKind::BehindNegative => {
                                    if found.is_some() {
                                        if !backtrack(&mut stack, &mut state) {
                                            return Ok(None);
                                        }
                                    } else {
                                        state.pc = end;
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }
                Inst::Return => {
                    if required_end.is_none_or(|end| state.pos == end) {
                        return Ok(Some(state));
                    }
                    if !backtrack(&mut stack, &mut state) {
                        return Ok(None);
                    }
                }
                Inst::Match => {
                    if required_end.is_none() {
                        return Ok(Some(state));
                    }
                    if !backtrack(&mut stack, &mut state) {
                        return Ok(None);
                    }
                }
            }
        }
    }

    fn match_backref(
        &self,
        chars: &[char],
        state: &VmState,
        group: usize,
        case_insensitive: bool,
    ) -> Option<usize> {
        if group > self.groups {
            return None;
        }
        let start = state.caps[2 * group]?;
        let end = state.caps[2 * group + 1]?;
        if end < start {
            return None;
        }
        let length = end - start;
        if state.pos + length > chars.len() {
            return None;
        }
        let matched = (0..length).all(|offset| {
            chars_equal(
                chars[start + offset],
                chars[state.pos + offset],
                case_insensitive,
            )
        });
        matched.then_some(length)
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
                &self.names,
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

fn backtrack(stack: &mut Vec<VmState>, state: &mut VmState) -> bool {
    if let Some(next) = stack.pop() {
        *state = next;
        true
    } else {
        false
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
    fn matches(&self, ch: char) -> bool {
        match self {
            Self::Literal {
                ch: expected,
                case_insensitive,
            } => chars_equal(*expected, ch, *case_insensitive),
            Self::Any { dotall } => *dotall || ch != '\n',
            Self::Class {
                class,
                case_insensitive,
            } => class.matches(ch, *case_insensitive),
            Self::Unicode {
                property,
                negated,
                case_insensitive,
            } => {
                let mut matched = property.matches(ch);
                if !matched && *case_insensitive {
                    matched = char_variants(ch)
                        .into_iter()
                        .any(|variant| property.matches(variant));
                }
                if *negated { !matched } else { matched }
            }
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
            Self::Perl(class) => class.matches(ch),
            Self::Posix(name) => posix_matches(name, ch),
            Self::Unicode { property, negated } => {
                let mut matched = property.matches(ch);
                if !matched && ci {
                    matched = char_variants(ch)
                        .into_iter()
                        .any(|variant| property.matches(variant));
                }
                if *negated { !matched } else { matched }
            }
        }
    }
}

impl PerlClass {
    fn matches(self, ch: char) -> bool {
        match self {
            Self::Digit => ch.is_numeric(),
            Self::NotDigit => !ch.is_numeric(),
            Self::Word => is_word(ch),
            Self::NotWord => !is_word(ch),
            Self::Space => ch.is_whitespace(),
            Self::NotSpace => !ch.is_whitespace(),
            Self::Horizontal => is_horizontal_space(ch),
            Self::NotHorizontal => !is_horizontal_space(ch),
            Self::Vertical => is_vertical_space(ch),
            Self::NotVertical => !is_vertical_space(ch),
        }
    }
}

fn is_horizontal_space(ch: char) -> bool {
    ch == '\t'
        || ch == ' '
        || matches!(
            ch,
            '\u{00A0}' | '\u{1680}' | '\u{180E}' | '\u{2000}'
                ..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
        )
}

fn is_vertical_space(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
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
    flags: Flags,
    names: HashMap<String, usize>,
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

    fn skip_ignored(&mut self) {
        if !self.flags.extended {
            return;
        }
        loop {
            match self.peek() {
                Some(ch) if ch.is_whitespace() => self.offset += 1,
                Some('#') => {
                    while let Some(ch) = self.peek() {
                        self.offset += 1;
                        if ch == '\n' {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    fn alternation(&mut self) -> Result<Node, String> {
        let mut branches = vec![self.sequence()?];
        loop {
            self.skip_ignored();
            if !self.take('|') {
                break;
            }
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
        loop {
            self.skip_ignored();
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => {}
            }
            let atom = self.atom()?;
            self.skip_ignored();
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
            '[' => {
                let class = self.class()?;
                Ok(Node::Class {
                    class,
                    case_insensitive: self.flags.case_insensitive,
                })
            }
            '.' => Ok(Node::Any {
                dotall: self.flags.dotall,
            }),
            '^' => Ok(Node::Assert(if self.flags.multiline {
                Anchor::LineStart
            } else {
                Anchor::TextStart
            })),
            '$' => Ok(Node::Assert(if self.flags.multiline {
                Anchor::LineEnd
            } else {
                Anchor::TextEndBeforeNewline
            })),
            '\\' => self.escape(),
            '*' | '+' | '?' => Err(format!("nothing to repeat before {ch:?}")),
            ')' => Err("unmatched ')'".into()),
            other => Ok(Node::Literal {
                ch: other,
                case_insensitive: self.flags.case_insensitive,
            }),
        }
    }

    fn group(&mut self) -> Result<Node, String> {
        if !self.take('?') {
            self.groups += 1;
            if self.groups > MAX_GROUPS {
                return Err("too many capture groups".into());
            }
            let index = self.groups;
            let outer = self.flags;
            let node = self.parse_group_body(outer)?;
            return Ok(Node::Group {
                index: Some(index),
                node: Box::new(node),
            });
        }
        match self.peek() {
            Some(':') => {
                self.offset += 1;
                let outer = self.flags;
                let node = self.parse_group_body(outer)?;
                Ok(Node::Group {
                    index: None,
                    node: Box::new(node),
                })
            }
            Some('=') => {
                self.offset += 1;
                let outer = self.flags;
                let node = self.parse_group_body(outer)?;
                Ok(Node::Look {
                    kind: LookKind::AheadPositive,
                    node: Box::new(node),
                })
            }
            Some('!') => {
                self.offset += 1;
                let outer = self.flags;
                let node = self.parse_group_body(outer)?;
                Ok(Node::Look {
                    kind: LookKind::AheadNegative,
                    node: Box::new(node),
                })
            }
            Some('>') => {
                self.offset += 1;
                let outer = self.flags;
                let node = self.parse_group_body(outer)?;
                Ok(Node::Atomic(Box::new(node)))
            }
            Some('#') => {
                self.offset += 1;
                loop {
                    let ch = self.next("unterminated regular-expression comment")?;
                    if ch == ')' {
                        break;
                    }
                }
                Ok(Node::Empty)
            }
            Some('<') => {
                self.offset += 1;
                match self.peek() {
                    Some('=') => {
                        self.offset += 1;
                        let outer = self.flags;
                        let node = self.parse_group_body(outer)?;
                        Ok(Node::Look {
                            kind: LookKind::BehindPositive,
                            node: Box::new(node),
                        })
                    }
                    Some('!') => {
                        self.offset += 1;
                        let outer = self.flags;
                        let node = self.parse_group_body(outer)?;
                        Ok(Node::Look {
                            kind: LookKind::BehindNegative,
                            node: Box::new(node),
                        })
                    }
                    Some(_) => self.named_capture('>'),
                    None => Err("unterminated group extension".into()),
                }
            }
            Some('\'') => {
                self.offset += 1;
                self.named_capture('\'')
            }
            Some('P') => {
                self.offset += 1;
                match self.peek() {
                    Some('<') => {
                        self.offset += 1;
                        self.named_capture('>')
                    }
                    Some('\'') => {
                        self.offset += 1;
                        self.named_capture('\'')
                    }
                    Some('=') => {
                        self.offset += 1;
                        let mut name = String::new();
                        loop {
                            let ch = self.next("unterminated named backreference")?;
                            if ch == ')' {
                                break;
                            }
                            name.push(ch);
                        }
                        let group = self.resolve_group_ref(&name)?;
                        Ok(Node::Backref {
                            group,
                            case_insensitive: self.flags.case_insensitive,
                        })
                    }
                    _ => Err("unsupported regular-expression group extension".into()),
                }
            }
            Some('i' | 'm' | 's' | 'x' | '-') => self.modifiers(),
            _ => Err("unsupported regular-expression group extension".into()),
        }
    }

    fn parse_group_body(&mut self, restore: Flags) -> Result<Node, String> {
        let node = self.alternation()?;
        self.flags = restore;
        self.skip_ignored();
        if !self.take(')') {
            return Err("unterminated group".into());
        }
        Ok(node)
    }

    fn named_capture(&mut self, terminator: char) -> Result<Node, String> {
        let mut name = String::new();
        loop {
            let ch = self.next("unterminated capture group name")?;
            if ch == terminator {
                break;
            }
            if !(ch.is_alphanumeric() || ch == '_') {
                return Err("invalid capture group name".into());
            }
            name.push(ch);
        }
        if name.is_empty() {
            return Err("empty capture group name".into());
        }
        if self.names.contains_key(&name) {
            return Err(format!("duplicate capture group name {name:?}"));
        }
        self.groups += 1;
        if self.groups > MAX_GROUPS {
            return Err("too many capture groups".into());
        }
        let index = self.groups;
        let outer = self.flags;
        let node = self.parse_group_body(outer)?;
        self.names.insert(name, index);
        Ok(Node::Group {
            index: Some(index),
            node: Box::new(node),
        })
    }

    fn modifiers(&mut self) -> Result<Node, String> {
        let outer = self.flags;
        let mut flags = outer;
        let mut enable = true;
        loop {
            match self.peek() {
                Some('i') => {
                    self.offset += 1;
                    flags.case_insensitive = enable;
                }
                Some('m') => {
                    self.offset += 1;
                    flags.multiline = enable;
                }
                Some('s') => {
                    self.offset += 1;
                    flags.dotall = enable;
                }
                Some('x') => {
                    self.offset += 1;
                    flags.extended = enable;
                }
                Some('-') if enable => {
                    self.offset += 1;
                    enable = false;
                }
                Some(':') => {
                    self.offset += 1;
                    self.flags = flags;
                    let node = self.parse_group_body(outer)?;
                    return Ok(Node::Group {
                        index: None,
                        node: Box::new(node),
                    });
                }
                Some(')') => {
                    self.offset += 1;
                    self.flags = flags;
                    return Ok(Node::Empty);
                }
                _ => return Err("unsupported regular-expression modifier group".into()),
            }
        }
    }

    fn escape(&mut self) -> Result<Node, String> {
        let ch = self.next("unexpected end of escape sequence")?;
        let ci = self.flags.case_insensitive;
        Ok(match ch {
            'A' => Node::Assert(Anchor::TextStart),
            'z' => Node::Assert(Anchor::TextEnd),
            'Z' => Node::Assert(Anchor::TextEndBeforeNewline),
            'b' => Node::Assert(Anchor::WordBoundary),
            'B' => Node::Assert(Anchor::NotWordBoundary),
            'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'h' | 'H' | 'v' | 'V' => self.perl_class_node(ch),
            'R' => Node::Alt(vec![
                Node::Concat(vec![
                    Node::Literal {
                        ch: '\r',
                        case_insensitive: false,
                    },
                    Node::Literal {
                        ch: '\n',
                        case_insensitive: false,
                    },
                ]),
                Node::Class {
                    class: CharClass {
                        negated: false,
                        items: vec![ClassItem::Perl(PerlClass::Vertical)],
                    },
                    case_insensitive: false,
                },
            ]),
            'N' => Node::Any { dotall: false },
            'n' => Node::Literal {
                ch: '\n',
                case_insensitive: ci,
            },
            'r' => Node::Literal {
                ch: '\r',
                case_insensitive: ci,
            },
            't' => Node::Literal {
                ch: '\t',
                case_insensitive: ci,
            },
            'f' => Node::Literal {
                ch: '\x0c',
                case_insensitive: ci,
            },
            'a' => Node::Literal {
                ch: '\x07',
                case_insensitive: ci,
            },
            'e' => Node::Literal {
                ch: '\x1b',
                case_insensitive: ci,
            },
            'x' => Node::Literal {
                ch: self.hex_escape()?,
                case_insensitive: ci,
            },
            '0' => Node::Literal {
                ch: self.octal_escape('\0')?,
                case_insensitive: ci,
            },
            '1'..='9' => {
                let mut digits = String::new();
                digits.push(ch);
                while let Some(next) = self.peek() {
                    if next.is_ascii_digit() && digits.len() < 3 {
                        digits.push(next);
                        self.offset += 1;
                    } else {
                        break;
                    }
                }
                let group: usize = digits
                    .parse()
                    .map_err(|_| "invalid regular-expression backreference".to_string())?;
                if group == 0 || group > MAX_GROUPS {
                    return Err("regular-expression backreference is out of range".into());
                }
                Node::Backref {
                    group,
                    case_insensitive: ci,
                }
            }
            'g' => {
                let group = if self.take('{') {
                    let mut content = String::new();
                    loop {
                        let next = self.next("unterminated backreference")?;
                        if next == '}' {
                            break;
                        }
                        content.push(next);
                    }
                    self.resolve_group_ref(&content)?
                } else {
                    let mut digits = String::new();
                    while let Some(next) = self.peek() {
                        if next.is_ascii_digit() {
                            digits.push(next);
                            self.offset += 1;
                        } else {
                            break;
                        }
                    }
                    if digits.is_empty() {
                        return Err("invalid backreference".into());
                    }
                    let group: usize = digits
                        .parse()
                        .map_err(|_| "invalid regular-expression backreference".to_string())?;
                    if group == 0 || group > MAX_GROUPS {
                        return Err("regular-expression backreference is out of range".into());
                    }
                    group
                };
                Node::Backref {
                    group,
                    case_insensitive: ci,
                }
            }
            'k' => {
                let open = self.next("unterminated named backreference")?;
                let close = match open {
                    '<' => '>',
                    '\'' => '\'',
                    '{' => '}',
                    _ => return Err("invalid named backreference delimiter".into()),
                };
                let group = self.named_backref(close)?;
                Node::Backref {
                    group,
                    case_insensitive: ci,
                }
            }
            'p' | 'P' => {
                let (property, negated) = self.unicode_property(ch == 'P')?;
                Node::Unicode {
                    property,
                    negated,
                    case_insensitive: ci,
                }
            }
            'Q' | 'E' => Node::Literal {
                ch,
                case_insensitive: ci,
            },
            'G' => return Err("unsupported regular-expression escape \\G".into()),
            other => Node::Literal {
                ch: other,
                case_insensitive: ci,
            },
        })
    }

    fn octal_escape(&mut self, first: char) -> Result<char, String> {
        let mut digits = String::new();
        if first != '0' {
            digits.push(first);
        }
        while let Some(next) = self.peek() {
            if matches!(next, '0'..='7') && digits.len() < 2 {
                digits.push(next);
                self.offset += 1;
            } else {
                break;
            }
        }
        if digits.is_empty() {
            return Ok('\0');
        }
        let code =
            u32::from_str_radix(&digits, 8).map_err(|_| "invalid octal escape".to_string())?;
        char::from_u32(code).ok_or_else(|| "invalid octal escape".into())
    }

    fn named_backref(&mut self, terminator: char) -> Result<usize, String> {
        let mut name = String::new();
        loop {
            let ch = self.next("unterminated named backreference")?;
            if ch == terminator {
                break;
            }
            name.push(ch);
        }
        self.resolve_group_ref(&name)
    }

    fn resolve_group_ref(&self, raw: &str) -> Result<usize, String> {
        let text = raw.trim();
        if let Some(rest) = text.strip_prefix('-') {
            let offset: usize = rest
                .parse()
                .map_err(|_| format!("invalid relative backreference {text:?}"))?;
            if offset == 0 || offset > self.groups {
                return Err(format!("reference to unknown capture group {text:?}"));
            }
            return Ok(self.groups - offset + 1);
        }
        if let Ok(group) = text.parse::<usize>() {
            if group == 0 || group > MAX_GROUPS {
                return Err(format!("reference to unknown capture group {text:?}"));
            }
            return Ok(group);
        }
        self.names
            .get(text)
            .copied()
            .ok_or_else(|| format!("reference to unknown capture group {text:?}"))
    }

    fn unicode_property(&mut self, initial_negated: bool) -> Result<(Property, bool), String> {
        let mut content = String::new();
        if self.take('{') {
            loop {
                let ch = self.next("unterminated Unicode property")?;
                if ch == '}' {
                    break;
                }
                content.push(ch);
            }
        } else {
            content.push(self.next("unterminated Unicode property")?);
        }
        let mut negated = initial_negated;
        if let Some(rest) = content
            .strip_prefix('^')
            .or_else(|| content.strip_prefix('!'))
        {
            negated = !negated;
            content = rest.to_owned();
        }
        let property = Property::parse(&content)
            .ok_or_else(|| format!("unsupported Unicode property {content:?}"))?;
        Ok((property, negated))
    }

    fn perl_class_node(&self, ch: char) -> Node {
        let class = match ch {
            'd' => PerlClass::Digit,
            'D' => PerlClass::NotDigit,
            'w' => PerlClass::Word,
            'W' => PerlClass::NotWord,
            's' => PerlClass::Space,
            'S' => PerlClass::NotSpace,
            'h' => PerlClass::Horizontal,
            'H' => PerlClass::NotHorizontal,
            'v' => PerlClass::Vertical,
            'V' => PerlClass::NotVertical,
            _ => unreachable!(),
        };
        Node::Class {
            class: CharClass {
                negated: false,
                items: vec![ClassItem::Perl(class)],
            },
            case_insensitive: false,
        }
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
                'h' => ClassItem::Perl(PerlClass::Horizontal),
                'H' => ClassItem::Perl(PerlClass::NotHorizontal),
                'v' => ClassItem::Perl(PerlClass::Vertical),
                'V' => ClassItem::Perl(PerlClass::NotVertical),
                'R' => ClassItem::Perl(PerlClass::Vertical),
                'n' => ClassItem::Char('\n'),
                'r' => ClassItem::Char('\r'),
                't' => ClassItem::Char('\t'),
                'f' => ClassItem::Char('\x0c'),
                'a' => ClassItem::Char('\x07'),
                'e' => ClassItem::Char('\x1b'),
                'x' => ClassItem::Char(self.hex_escape()?),
                'b' => ClassItem::Char('\x08'),
                'p' | 'P' => {
                    let (property, negated) = self.unicode_property(escaped == 'P')?;
                    ClassItem::Unicode { property, negated }
                }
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
        let possessive = self.take('+');
        if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
            return Err("multiple repetition operators on one atom".into());
        }
        let node = Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            lazy,
        };
        if possessive {
            Ok(Node::Atomic(Box::new(node)))
        } else {
            Ok(node)
        }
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
    groups: usize,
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
            Node::Literal {
                ch,
                case_insensitive,
            } => {
                self.push(Inst::Char(CharMatcher::Literal {
                    ch: *ch,
                    case_insensitive: *case_insensitive,
                }))?;
                Ok(())
            }
            Node::Any { dotall } => {
                self.push(Inst::Char(CharMatcher::Any { dotall: *dotall }))?;
                Ok(())
            }
            Node::Class {
                class,
                case_insensitive,
            } => {
                self.push(Inst::Char(CharMatcher::Class {
                    class: class.clone(),
                    case_insensitive: *case_insensitive,
                }))?;
                Ok(())
            }
            Node::Unicode {
                property,
                negated,
                case_insensitive,
            } => {
                self.push(Inst::Char(CharMatcher::Unicode {
                    property: *property,
                    negated: *negated,
                    case_insensitive: *case_insensitive,
                }))?;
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
            Node::Backref {
                group,
                case_insensitive,
            } => {
                if *group > self.groups {
                    return Err(format!("reference to nonexistent group {group}"));
                }
                self.push(Inst::Backref {
                    group: *group,
                    case_insensitive: *case_insensitive,
                })?;
                Ok(())
            }
            Node::Repeat {
                node,
                min,
                max,
                lazy,
            } => self.repeat(node, *min, *max, *lazy),
            Node::Look { kind, node } => {
                let (min, max) =
                    if matches!(kind, LookKind::BehindPositive | LookKind::BehindNegative) {
                        let (min, max) = node_width(node)?;
                        let Some(max) = max else {
                            return Err("lookbehind assertion has unbounded length".into());
                        };
                        if max > MAX_LOOKBEHIND {
                            return Err(format!(
                                "lookbehind assertion exceeds {MAX_LOOKBEHIND} characters"
                            ));
                        }
                        (min.min(max), max)
                    } else {
                        (0, 0)
                    };
                let index = self.push(Inst::Look {
                    body: 0,
                    end: 0,
                    kind: *kind,
                    min,
                    max,
                })?;
                let body = self.code.len();
                self.compile(node)?;
                self.push(Inst::Return)?;
                let end = self.code.len();
                self.code[index] = Inst::Look {
                    body,
                    end,
                    kind: *kind,
                    min,
                    max,
                };
                Ok(())
            }
            Node::Atomic(node) => {
                let index = self.push(Inst::Look {
                    body: 0,
                    end: 0,
                    kind: LookKind::Atomic,
                    min: 0,
                    max: 0,
                })?;
                let body = self.code.len();
                self.compile(node)?;
                self.push(Inst::Return)?;
                let end = self.code.len();
                self.code[index] = Inst::Look {
                    body,
                    end,
                    kind: LookKind::Atomic,
                    min: 0,
                    max: 0,
                };
                Ok(())
            }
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

fn node_width(node: &Node) -> Result<(usize, Option<usize>), String> {
    match node {
        Node::Empty | Node::Assert(_) | Node::Look { .. } => Ok((0, Some(0))),
        Node::Literal { .. } | Node::Any { .. } | Node::Class { .. } | Node::Unicode { .. } => {
            Ok((1, Some(1)))
        }
        Node::Backref { .. } => Ok((1, None)),
        Node::Concat(nodes) => {
            let mut min = 0usize;
            let mut max = Some(0usize);
            for node in nodes {
                let (child_min, child_max) = node_width(node)?;
                min = min.saturating_add(child_min);
                max = match (max, child_max) {
                    (Some(left), Some(right)) => Some(left.saturating_add(right)),
                    _ => None,
                };
            }
            Ok((min, max))
        }
        Node::Alt(branches) => {
            let mut min = usize::MAX;
            let mut max = Some(0usize);
            for branch in branches {
                let (branch_min, branch_max) = node_width(branch)?;
                min = min.min(branch_min);
                max = match (max, branch_max) {
                    (Some(left), Some(right)) => Some(left.max(right)),
                    _ => None,
                };
            }
            Ok((min, max))
        }
        Node::Group { node, .. } => node_width(node),
        Node::Repeat { node, min, max, .. } => {
            let (child_min, child_max) = node_width(node)?;
            let total_min = child_min.saturating_mul(*min);
            let total_max = match (child_max, max) {
                (Some(0), _) => Some(0),
                (Some(width), Some(times)) => Some(width.saturating_mul(*times)),
                _ => None,
            };
            Ok((total_min, total_max))
        }
        Node::Atomic(node) => node_width(node),
    }
}

fn expand_replacement(
    replacement: &str,
    chars: &[char],
    found: &CaptureMatch,
    groups: usize,
    names: &HashMap<String, usize>,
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
                let value = capture_value(chars, found, ref_index);
                let (text, new_case, new_pending) = transform_value(value, case, pending_next);
                output.push_str(&text);
                case = new_case;
                pending_next = new_pending;
                index += consumed;
                continue;
            }
            if replacement.get(index + 1) == Some(&'+') && replacement.get(index + 2) == Some(&'{')
            {
                let mut end = index + 3;
                while end < replacement.len() && replacement[end] != '}' {
                    end += 1;
                }
                if end < replacement.len() {
                    let name: String = replacement[index + 3..end].iter().collect();
                    if let Some(&group) = names.get(&name) {
                        let value = capture_value(chars, found, group);
                        let (text, new_case, new_pending) =
                            transform_value(value, case, pending_next);
                        output.push_str(&text);
                        case = new_case;
                        pending_next = new_pending;
                        index = end + 1;
                        continue;
                    }
                }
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

fn capture_value(chars: &[char], found: &CaptureMatch, group: usize) -> String {
    if group == 0 {
        chars[found.start..found.end].iter().collect()
    } else if let Some(Some((start, end))) = found.captures.get(group - 1) {
        chars[*start..*end].iter().collect()
    } else {
        String::new()
    }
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
        assert_eq!(replace("a.b", "X", "a\nb"), "a\nb");
        assert_eq!(replace("(?s)a.b", "X", "a\nb"), "X");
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
        assert_eq!(replace(r"\h+", " ", "A\t B"), "A B");
        assert_eq!(replace(r"\R", "|", "a\r\nb\nc"), "a|b|c");
        assert_eq!(replace(r"\v", "|", "a\u{2028}b"), "a|b");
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
    fn lookahead_and_lookbehind_assertions() {
        assert_eq!(replace(r"foo(?=bar)", "X", "foobar foobaz"), "Xbar foobaz");
        assert_eq!(replace(r"foo(?!bar)", "X", "foobar foobaz"), "foobar Xbaz");
        assert_eq!(
            replace(r"(?<=The\s)(\w+)", "X", "The Quick Brown"),
            "The X Brown"
        );
        assert_eq!(
            replace(r"(?<!un)happy", "sad", "happy unhappy"),
            "sad unhappy"
        );
        assert_eq!(
            replace(
                r"The\s+(?=Quick\s+(\w+))(\w+)\s+(\w+)",
                "Look $3-$2-$1",
                "The Quick Brown"
            ),
            "Look Brown-Quick-Brown"
        );
        assert_eq!(replace(r"(?=(a+))\1", "X", "aaaa"), "X");
        assert_eq!(replace(r"(?<=ab|bc)(\w)", "[$1]", "abc"), "ab[c]");
    }

    #[test]
    fn backreferences_named_groups_and_relative_references() {
        assert_eq!(replace(r"(\w+)\s+\1", "$1", "echo echo rest"), "echo rest");
        assert_eq!(
            replace(r"(?'word'\w+)\s+\k'word'", "DUP($1)", "echo echo rest"),
            "DUP(echo) rest"
        );
        assert_eq!(
            replace(r"(?<word>echo)\s+\k<word>", "DUP($1)", "echo echo rest"),
            "DUP(echo) rest"
        );
        assert_eq!(replace(r"(a)(b)\g{-1}", "X", "abb"), "X");
        assert_eq!(replace(r"(a)(b)\g{1}", "X", "aba"), "X");
        assert_eq!(
            replace(r"(?i)HELLO\s+(\w+)", "CI($1)", "hello World"),
            "CI(World)"
        );
        assert_eq!(replace(r"(?i:(a)\1)", "X", "aA"), "X");
        assert_eq!(replace(r"(a)\1", "X", "aA"), "aA");
    }

    #[test]
    fn inline_modifiers_and_extended_patterns() {
        assert_eq!(
            replace(r"(?i:foo)\s+(\w+)\s+\1", "REPEAT($1)", "FOO Baz Baz"),
            "REPEAT(Baz)"
        );
        assert_eq!(replace(r"(?i:abc)(?-i:DEF)", "X", "ABCDEF"), "X");
        assert_eq!(replace(r"(?i)abc(?-i:DEF)", "X", "ABCDEF"), "X");
        assert_eq!(replace(r"(?i)abc(?-i:DEF)", "X", "ABCdef"), "ABCdef");
        assert_eq!(replace(r"(?i:abc)(?-i:DEF)", "X", "ABCdef"), "ABCdef");
        assert_eq!(replace(r"(?m)^(\w+)$", "[$1]", "a\nb"), "[a]\n[b]");
        assert_eq!(replace(r"a^b$", "X", "a\nb"), "a\nb");
        assert_eq!(replace(r"(?x: a \s+ b )", "X", "a b c"), "X c");
        assert_eq!(
            replace(
                r"(?x) a \s+ b \s+ # commentary
 c",
                "X",
                "a b c"
            ),
            "X"
        );
        assert_eq!(replace(r"(?#comment)foo", "bar", "foo"), "bar");
    }

    #[test]
    fn unicode_properties_and_case_insensitivity() {
        assert_eq!(replace(r"\p{Lu}+", "X", "ABC def É"), "X def X");
        assert_eq!(replace(r"\p{Ll}+", "X", "abc DEF"), "X DEF");
        assert_eq!(replace(r"\p{L}+", "X", "abc123é"), "X123X");
        assert_eq!(replace(r"\p{Nd}+", "X", "42abc"), "Xabc");
        assert_eq!(replace(r"\p{P}+", "X", "a,b;c"), "aXbXc");
        assert_eq!(replace(r"\p{S}+", "X", "a+b=c"), "aXbXc");
        assert_eq!(replace(r"\P{L}+", "_", "ab12cd"), "ab_cd");
        assert_eq!(replace(r"(?i:\p{Lu}+)", "X", "abc"), "X");
        assert_eq!(replace(r"[\p{Lu}\p{Nd}]+", "X", "A1 z"), "X z");
        assert_eq!(replace(r"(?i:hello)", "X", "HELLO"), "X");
        assert!(
            Regex::compile(r"\p{Script=Latin}", false)
                .unwrap_err()
                .contains("unsupported Unicode property")
        );
        assert!(
            Regex::compile(r"\p{Greek}", false)
                .unwrap_err()
                .contains("unsupported Unicode property")
        );
    }

    #[test]
    fn atomic_groups_possessive_quantifiers_and_quoted_escapes() {
        assert_eq!(replace(r"(?>a+)a", "X", "aaa"), "aaa");
        assert_eq!(replace(r"a++a", "X", "aaa"), "aaa");
        assert_eq!(replace(r"a+?a", "X", "aaa"), "Xa");
        assert_eq!(replace(r"(?>a|ab)c", "X", "abc"), "abc");
        assert_eq!(replace(r"(?:ab|a)c", "X", "abc"), "X");
        assert_eq!(replace(r"\Qfoo\E", "X", "QfooE foo"), "X foo");
        assert_eq!(replace(r"[\Qx\E]", "X", "QxE"), "XXX");
    }

    #[test]
    fn named_replacement_and_unicode_property_rejections() {
        let regex = Regex::compile(r"(?'word'\w+)\s+(?'num'\d+)", false).unwrap();
        assert_eq!(
            regex.replace_all("Foo 42", "$+{num}/$+{word}").unwrap(),
            "42/Foo"
        );
        for pattern in [
            r"(?|a)",
            r"(?{1})",
            r"(??{1})",
            r"(?<=a*)",
            r"(?<=a{300})",
            r"\G",
            r"\g{99}",
            "[z-a]",
            "(",
            r"(?<name>a)(?<name>b)",
        ] {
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
