//! Replaces calls of simple macros the way [`TexEngine`](super::TexEngine)
//! expands them, with the same expansion records and token origins.

use super::{EXECUTED, Lexicon, MAX_DEPTH, MAX_TOKENS};
use crate::source::{DefinitionIndex, MAX_TRACE_BYTES};
use crate::tex::{CatCode, MAX_EXPANSION_DEPTH, MAX_UNPRODUCTIVE_EXPANSIONS, TexToken};
use crate::tex::{TexTokenKind, TexTokenKind::Character};
use crate::{ExpansionTrace, Origin, SourceMap};

/// Both limits stay below the engine's, which then reports its own errors.
const MAX_FRAMES: usize = MAX_EXPANSION_DEPTH / 2;
const MAX_CALLS: usize = MAX_UNPRODUCTIVE_EXPANSIONS / 2;

/// A token of a macro body or argument.
#[derive(Clone, Copy)]
enum Item {
    Token(TexToken),
    Parameter(u8),
}

#[derive(Clone, Copy)]
struct Range {
    start: u32,
    end: u32,
}

struct Macro {
    name: u32,
    parameters: u8,
    body: Range,
    definition: Origin,
}

/// Items still to be read for one call. Arguments hold no parameters.
struct Frame {
    items: Range,
    trace: u32,
    first_argument: u32,
}

struct Reader<'a> {
    source: std::slice::Iter<'a, TexToken>,
    /// Every body and captured argument.
    items: Vec<Item>,
    arguments: Vec<Range>,
    frames: Vec<Frame>,
}

/// Returns the executed tokens, or nothing when the engine has to execute them.
pub(super) fn execute(
    lexicon: &Lexicon,
    raw: &[TexToken],
    source_map: &mut SourceMap,
) -> Option<Vec<TexToken>> {
    let mut reader = Reader {
        source: raw.iter(),
        items: Vec::with_capacity(raw.len()),
        arguments: Vec::new(),
        frames: Vec::new(),
    };
    let mut macros: Vec<Macro> = Vec::new();
    // The current macro of each name, plus one.
    let mut current = vec![0_u32; source_map.names.len()];
    let mut definitions = DefinitionIndex::default();
    let mut output = Vec::with_capacity(raw.len());
    let mut depth = 0_usize;
    while let Some(mut token) = reader.next() {
        match token.kind {
            TexTokenKind::Control(name) => {
                if let Some(index) = current[name as usize].checked_sub(1) {
                    if source_map.expansions.len() == MAX_CALLS {
                        return None;
                    }
                    let called = &macros[index as usize];
                    let first_argument = reader.arguments.len() as u32;
                    for _ in 0..called.parameters {
                        reader.read_argument()?;
                    }
                    let trace = ExpansionTrace {
                        call: token.origin,
                        definition: called.definition,
                        name,
                    };
                    let trace = source_map
                        .expansions
                        .push(trace, &mut definitions, MAX_TRACE_BYTES)
                        .ok()?;
                    reader.enter(called.body, trace, first_argument)?;
                    continue;
                }
                if lexicon.def == Some(name) {
                    // Definitions in groups are local, and those in bodies move.
                    if depth != 0 || !reader.frames.is_empty() {
                        return None;
                    }
                    let defined = reader.read_definition(source_map)?;
                    let name = defined.name as usize;
                    macros.push(defined);
                    current[name] = macros.len() as u32;
                    continue;
                }
                if let Some(&returned) = lexicon.returned.get(name as usize) {
                    if returned == EXECUTED {
                        return None;
                    }
                    token.kind = TexTokenKind::Control(returned);
                }
            }
            Character(_, CatCode::BeginGroup) => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return None;
                }
            }
            Character(_, CatCode::EndGroup) => depth = depth.checked_sub(1)?,
            Character(_, CatCode::Parameter) => return None,
            _ => {}
        }
        if output.len() == MAX_TOKENS {
            return None;
        }
        output.push(token);
    }
    (depth == 0).then_some(output)
}

impl Reader<'_> {
    fn next(&mut self) -> Option<TexToken> {
        while let Some(frame) = self.frames.last_mut() {
            let Range { start, end } = frame.items;
            if start == end {
                self.frames.pop();
                continue;
            }
            frame.items.start += 1;
            match self.items[start as usize] {
                Item::Token(mut token) => {
                    token.origin.expansion = Some(frame.trace);
                    return Some(token);
                }
                Item::Parameter(index) => {
                    // The argument belongs to a frame that `enter` admitted
                    // together with room for it.
                    let items = self.arguments[(frame.first_argument + u32::from(index)) as usize];
                    let trace = frame.trace;
                    self.frames.push(Frame {
                        items,
                        trace,
                        first_argument: 0,
                    });
                }
            }
        }
        self.source.next().copied()
    }

    fn enter(&mut self, items: Range, trace: u32, first_argument: u32) -> Option<()> {
        while let Some(frame) = self.frames.last()
            && frame.items.start == frame.items.end
        {
            self.frames.pop();
        }
        self.frames.push(Frame {
            items,
            trace,
            first_argument,
        });
        (self.frames.len() <= MAX_FRAMES).then_some(())
    }

    fn capture(&mut self, start: usize) -> Option<Range> {
        (self.items.len() <= MAX_TOKENS).then_some(Range {
            start: start as u32,
            end: self.items.len() as u32,
        })
    }

    /// Reads an undelimited argument.
    fn read_argument(&mut self) -> Option<()> {
        let mut token = self.next()?;
        while token.kind == TexTokenKind::Space {
            token = self.next()?;
        }
        let start = self.items.len();
        match token.kind {
            Character(_, CatCode::EndGroup | CatCode::Parameter) => return None,
            Character(_, CatCode::BeginGroup) => self.read_group(None)?,
            _ => self.items.push(Item::Token(token)),
        }
        let argument = self.capture(start)?;
        self.arguments.push(argument);
        Some(())
    }

    /// Reads the rest of a group, without its closing brace, into the items.
    /// Parameter characters are read in the body of a definition.
    fn read_group(&mut self, parameters: Option<u8>) -> Option<()> {
        let mut depth = 0_usize;
        loop {
            let token = self.next()?;
            match token.kind {
                Character(_, CatCode::BeginGroup) => depth += 1,
                Character(_, CatCode::EndGroup) => {
                    if depth == 0 {
                        return Some(());
                    }
                    depth -= 1;
                }
                Character(_, CatCode::Parameter) => {
                    // Only a definition folds two parameter characters
                    // together. Defer literal parameter arguments to TeX.
                    let parameters = parameters?;
                    let number = self.next()?;
                    let item = match number.kind {
                        Character(_, CatCode::Parameter) => Item::Token(number),
                        Character(digit @ '1'..='9', CatCode::Other)
                            if digit as u8 - b'0' <= parameters =>
                        {
                            Item::Parameter(digit as u8 - b'1')
                        }
                        _ => return None,
                    };
                    self.items.push(item);
                    continue;
                }
                _ => {}
            }
            self.items.push(Item::Token(token));
            if self.items.len() > MAX_TOKENS {
                return None;
            }
        }
    }

    /// Reads what follows the definition primitive in the source.
    fn read_definition(&mut self, source_map: &SourceMap) -> Option<Macro> {
        let mut target = self.next()?;
        while target.kind == TexTokenKind::Space {
            target = self.next()?;
        }
        let TexTokenKind::Control(name) = target.kind else {
            return None;
        };
        if super::reserved(&source_map.names[name as usize]) {
            return None;
        }
        let mut parameters = 0;
        loop {
            match self.next()?.kind {
                Character(_, CatCode::BeginGroup) => break,
                Character(_, CatCode::Parameter) => {}
                _ => return None,
            }
            let number = Character(char::from(b'1' + parameters), CatCode::Other);
            if parameters == 9 || self.next()?.kind != number {
                return None;
            }
            parameters += 1;
        }
        let start = self.items.len();
        self.read_group(Some(parameters))?;
        Some(Macro {
            name,
            parameters,
            body: self.capture(start)?,
            definition: target.origin,
        })
    }
}
