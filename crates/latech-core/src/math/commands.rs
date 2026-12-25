//! Constant-time lookup in the shared command registry.
use super::accent::{self, Mark, Side};
use super::{Class, Limits, MathDeclaration, MathStyle, OPERATORS, SYMBOLS, arrow};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub(super) enum Command {
    Symbol(char, Class),
    Operator(&'static str, bool),
    Arrow(char),
    Accent(Side, Mark),
    RowEnd,
    EnvironmentEnd,
    Right,
    Middle,
    Declaration(MathDeclaration),
    Style(MathStyle),
    Choice,
    Limits(Limits),
    /// Handled by name, or unsupported.
    Other,
}

const STRUCTURE: &[(&str, Command)] = &[
    ("\\", Command::RowEnd),
    ("cr", Command::RowEnd),
    ("end", Command::EnvironmentEnd),
    ("right", Command::Right),
    ("middle", Command::Middle),
    ("color", Command::Declaration(MathDeclaration::Color)),
    (
        "begingroup",
        Command::Declaration(MathDeclaration::BeginGroup),
    ),
    ("endgroup", Command::Declaration(MathDeclaration::EndGroup)),
    ("displaystyle", Command::Style(MathStyle::Display)),
    ("textstyle", Command::Style(MathStyle::Text)),
    ("scriptstyle", Command::Style(MathStyle::Script)),
    ("scriptscriptstyle", Command::Style(MathStyle::ScriptScript)),
    ("mathchoice", Command::Choice),
    ("limits", Command::Limits(Limits::Always)),
    ("nolimits", Command::Limits(Limits::Never)),
    ("displaylimits", Command::Limits(Limits::Display)),
];

const SLOTS: usize = 1024;

struct Registry {
    slots: Box<[Option<(&'static str, Command)>]>,
    /// The first class listed for each character, ordered by character.
    classes: Box<[(char, Class)]>,
}

fn slot(name: &str) -> usize {
    let mix = |hash: u32, byte| hash.wrapping_mul(37) ^ u32::from(byte);
    let hash = name.bytes().fold(name.len() as u32, mix);
    (hash.wrapping_mul(0x9e37_79b1) >> 22) as usize
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut slots = vec![None; SLOTS].into_boxed_slice();
        let symbols = SYMBOLS
            .iter()
            .map(|&(name, c, class)| (name, Command::Symbol(c, class)));
        let operators = OPERATORS
            .iter()
            .map(|&(name, text, limits)| (name, Command::Operator(text, limits)));
        let arrows = arrow::COMMANDS
            .iter()
            .map(|&(name, c)| (name, Command::Arrow(c)));
        let accents = accent::COMMANDS
            .iter()
            .chain(accent::EXTENSIONS)
            .map(|&(name, side, mark)| (name, Command::Accent(side, mark)));
        let commands = symbols.chain(operators).chain(arrows).chain(accents);
        for (name, command) in commands.chain(STRUCTURE.iter().copied()) {
            let mut index = slot(name);
            while slots[index].is_some() {
                index = (index + 1) % SLOTS;
            }
            slots[index] = Some((name, command));
        }
        let mut classes: Vec<_> = SYMBOLS.iter().map(|&(_, c, class)| (c, class)).collect();
        classes.sort_by_key(|entry| entry.0);
        classes.dedup_by_key(|entry| entry.0);
        Registry {
            slots,
            classes: classes.into_boxed_slice(),
        }
    })
}

pub(super) fn find(name: &str) -> Command {
    let slots = &registry().slots;
    let mut index = slot(name);
    while let Some((candidate, command)) = slots[index] {
        if candidate == name {
            return command;
        }
        index = (index + 1) % SLOTS;
    }
    Command::Other
}

pub(super) fn symbol_class(c: char) -> Class {
    let classes = &registry().classes;
    classes
        .binary_search_by_key(&c, |entry| entry.0)
        .map_or(Class::Ord, |index| classes[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::command_names;

    #[test]
    fn registry_finds_every_name_and_only_registered_names() {
        for &(name, c, class) in SYMBOLS {
            assert!(
                matches!(find(name), Command::Symbol(x, y) if x == c && y == class),
                "{name}"
            );
            let first = SYMBOLS.iter().find(|entry| entry.1 == c).unwrap();
            assert_eq!(symbol_class(c), first.2, "{name}");
        }
        for &(name, text, limits) in OPERATORS {
            assert!(
                matches!(find(name), Command::Operator(x, y) if x == text && y == limits),
                "{name}"
            );
        }
        let mut names: Vec<_> = command_names().collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "registered names are unique");
        for name in ["", "frac", "alph", "alphaa", "unknown"] {
            assert!(matches!(find(name), Command::Other), "{name}");
        }
        assert_eq!(symbol_class('漢'), Class::Ord);
    }
}
