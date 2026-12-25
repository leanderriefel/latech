//! Direct tokenizer for math sources that only the native bootstrap reads.
//!
//! Bare expressions rarely define macros or change categories. Under the
//! bootstrap's fixed categories every such token already is what executing it
//! would return, so no engine needs to run. Sources with `\\def` replace calls
//! of simple macros, whose parameters have no delimiters, in a second pass.
//! Anything else that could expand, assign, raise an error or end a paragraph
//! gives up and leaves the source to [`TexEngine`](super::TexEngine), which stays the only
//! definition of those cases.
//!
//! The names and results of the bootstrap come from a generated table, since
//! creating the first engine takes longer than rendering many expressions. A
//! test compares it with the engine and prints how to write it again.

mod bootstrap;
mod macros;

use bootstrap::BOOTSTRAP;

use super::{CatCode, TexToken, TexTokenKind, default_ascii_catcodes, default_unicode_catcode};
use crate::{ControlNames, Origin, SourceMap, SourceText, Span};

/// Marks a control sequence that has to be executed.
const EXECUTED: u32 = u32::MAX;
const VACANT: u32 = u32::MAX;
/// Distinct control names beyond the bootstrap's own ones.
const MAX_NEW_NAMES: usize = 256;
const MAX_DEPTH: usize = 128;
const MAX_TOKENS: usize = 262_144;

pub(crate) struct PlainMath {
    pub tokens: Vec<TexToken>,
    pub source_map: SourceMap,
}

struct Lexicon {
    categories: [CatCode; 128],
    names: ControlNames,
    /// Open-addressed name identities. The length is a power of two.
    slots: Vec<u32>,
    /// The control that each bootstrap name returns when executed.
    returned: Vec<u32>,
    /// The name of the definition primitive.
    def: Option<u32>,
}

fn hash(name: &[u8]) -> usize {
    let hash = name.iter().fold(name.len() as u32, |hash, &byte| {
        (hash.rotate_left(5) ^ u32::from(byte)).wrapping_mul(0x9e37_79b1)
    });
    (hash ^ hash >> 15) as usize
}

/// Whether execution rejects an unresolved control for its spelling alone.
fn reserved(name: &str) -> bool {
    matches!(
        name,
        "begingroup" | "endgroup" | "protected" | "unless" | "par"
    ) || name.starts_with("if")
}

/// The control names that every engine starts with, in ID order. Source maps of
/// native math share their storage.
pub fn bootstrap_names() -> ControlNames {
    thread_local! {
        static NAMES: ControlNames = {
            let mut names = ControlNames::default();
            for (name, _) in BOOTSTRAP {
                names.push((*name).to_owned());
            }
            names
        };
    }
    NAMES.with(ControlNames::clone)
}

impl Lexicon {
    fn new() -> Self {
        let mut slots = vec![VACANT; (BOOTSTRAP.len() * 4).next_power_of_two()];
        let mask = slots.len() - 1;
        let mut def = None;
        for (id, (name, _)) in (0..).zip(BOOTSTRAP) {
            if *name == "def" {
                def = Some(id);
            }
            let mut slot = hash(name.as_bytes()) & mask;
            while slots[slot] != VACANT {
                slot = (slot + 1) & mask;
            }
            slots[slot] = id;
        }
        Self {
            categories: default_ascii_catcodes(),
            names: bootstrap_names(),
            slots,
            returned: BOOTSTRAP.iter().map(|(_, returned)| *returned).collect(),
            def,
        }
    }

    fn find(&self, name: &str) -> Option<u32> {
        let mask = self.slots.len() - 1;
        let mut slot = hash(name.as_bytes()) & mask;
        loop {
            let id = self.slots[slot];
            if id == VACANT {
                return None;
            }
            if self.names[id as usize] == name {
                return Some(id);
            }
            slot = (slot + 1) & mask;
        }
    }
}

/// Returns the tokens and source map that executing `source` in a new engine
/// would produce, or nothing when it has to be executed.
pub(crate) fn tokenize(source: &str) -> Option<PlainMath> {
    thread_local! {
        static LEXICON: Lexicon = Lexicon::new();
    }
    LEXICON.with(|lexicon| {
        if !source.contains("\\def") {
            return lexicon.scan::<false>(source);
        }
        let mut plain = lexicon.scan::<true>(source)?;
        plain.tokens = macros::execute(lexicon, &plain.tokens, &mut plain.source_map)?;
        Some(plain)
    })
}

impl Lexicon {
    /// Scans every token of a source. With `RAW`, controls keep their own names
    /// and parameter characters stay, for [`macros::execute`] to read.
    fn scan<const RAW: bool>(&self, source: &str) -> Option<PlainMath> {
        let mut tokens = Vec::with_capacity(source.len().min(1024) + 1);
        let mut new_names: Vec<&str> = Vec::new();
        let mut new_hashes: Vec<usize> = Vec::new();
        let bytes = source.as_bytes();
        let mut depth = 0_usize;
        let mut cursor = 0;
        while cursor < bytes.len() {
            let raw_end = bytes[cursor..]
                .iter()
                .position(|byte| matches!(byte, b'\r' | b'\n'))
                .map_or(bytes.len(), |length| cursor + length);
            let next = match &bytes[raw_end..] {
                [b'\r', b'\n', ..] => raw_end + 2,
                [] => raw_end,
                _ => raw_end + 1,
            };
            let mut end = raw_end;
            while end > cursor && bytes[end - 1] == b' ' {
                end -= 1;
            }
            let (mut blank, mut spaced, mut comment) = (true, true, false);
            while cursor < end {
                if tokens.len() >= MAX_TOKENS {
                    return None;
                }
                let start = cursor;
                let byte = bytes[cursor];
                let mut push = |kind, end| {
                    let span = Span { start, end };
                    let origin = Origin {
                        span,
                        expansion: None,
                    };
                    tokens.push(TexToken { kind, origin });
                };
                if !byte.is_ascii() {
                    let ch = source[cursor..].chars().next()?;
                    cursor += ch.len_utf8();
                    push(
                        TexTokenKind::Character(ch, default_unicode_catcode(ch)),
                        cursor,
                    );
                    (blank, spaced) = (false, false);
                    continue;
                }
                cursor += 1;
                let category = self.categories[usize::from(byte)];
                match category {
                    CatCode::Escape => {
                        let &first = bytes[cursor..end].first()?;
                        if !first.is_ascii()
                            || (first == b'^' && bytes[cursor..end].get(1) == Some(&b'^'))
                        {
                            return None;
                        }
                        cursor += 1;
                        let word = first.is_ascii_alphabetic();
                        if word {
                            while cursor < end && bytes[cursor].is_ascii_alphabetic() {
                                cursor += 1;
                            }
                            // Other alphabetic characters continue the name.
                            if cursor < end
                                && !bytes[cursor].is_ascii()
                                && source[cursor..].starts_with(char::is_alphabetic)
                            {
                                return None;
                            }
                        }
                        let name = &source[start + 1..cursor];
                        // Even a discarded short macro argument has to reject
                        // a paragraph while scanning it.
                        if RAW && name == "par" {
                            return None;
                        }
                        let id = match self.find(name) {
                            Some(id) if RAW => id,
                            Some(id) => match self.returned[id as usize] {
                                EXECUTED => return None,
                                id => id,
                            },
                            None => {
                                if reserved(name) {
                                    return None;
                                }
                                let hash = hash(name.as_bytes());
                                let known = new_hashes
                                    .iter()
                                    .zip(&new_names)
                                    .position(|(known, text)| *known == hash && *text == name);
                                let index = known.unwrap_or(new_names.len());
                                if known.is_none() {
                                    if index == MAX_NEW_NAMES {
                                        return None;
                                    }
                                    new_names.push(name);
                                    new_hashes.push(hash);
                                }
                                (self.names.len() + index) as u32
                            }
                        };
                        push(TexTokenKind::Control(id), cursor);
                        (blank, spaced) = (false, word || matches!(first, b' ' | b'\t'));
                        continue;
                    }
                    CatCode::Space => {
                        if !spaced {
                            push(TexTokenKind::Space, cursor);
                        }
                        spaced = true;
                        continue;
                    }
                    CatCode::Comment => {
                        comment = true;
                        break;
                    }
                    CatCode::Active => push(TexTokenKind::Active(char::from(byte)), cursor),
                    CatCode::BeginGroup => {
                        depth += 1;
                        if depth > MAX_DEPTH {
                            return None;
                        }
                        push(TexTokenKind::Character('{', category), cursor);
                    }
                    CatCode::EndGroup => {
                        depth = depth.checked_sub(1)?;
                        push(TexTokenKind::Character('}', category), cursor);
                    }
                    CatCode::Parameter if RAW => {
                        push(TexTokenKind::Character(char::from(byte), category), cursor);
                    }
                    CatCode::Superscript if bytes.get(cursor) == Some(&byte) => return None,
                    CatCode::AlignmentTab
                    | CatCode::Superscript
                    | CatCode::Subscript
                    | CatCode::Letter
                    | CatCode::Other => {
                        push(TexTokenKind::Character(char::from(byte), category), cursor);
                    }
                    _ => return None,
                }
                (blank, spaced) = (false, false);
            }
            if tokens.len() >= MAX_TOKENS {
                return None;
            }
            if !comment {
                // The end of a blank line is a paragraph.
                if blank {
                    return None;
                }
                if !spaced {
                    let span = Span {
                        start: raw_end,
                        end: next,
                    };
                    tokens.push(TexToken {
                        kind: TexTokenKind::Space,
                        origin: Origin {
                            span,
                            expansion: None,
                        },
                    });
                }
            }
            cursor = next;
        }
        if depth != 0 {
            return None;
        }
        let mut source_map = SourceMap::default();
        let span = Span {
            start: 0,
            end: source.len(),
        };
        source_map.push_source("<memory>".into(), SourceText::utf8(source), span, None);
        source_map.names = self.names.clone();
        for name in new_names {
            source_map.names.push(name.to_owned());
        }
        Some(PlainMath { tokens, source_map })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tex::{Key, Meaning, Primitive, TexEngine, math_execution};

    /// The control that executing a bootstrap name returns, if it needs nothing
    /// else. Reserved spellings always need execution.
    fn returned_by(engine: &TexEngine<'_>, id: u32, name: &str) -> Option<u32> {
        let output = match engine.bindings.get(&Key::Control(id)) {
            None | Some(Meaning::Undefined) => Some(id),
            Some(&Meaning::Token(TexTokenKind::Control(target))) => Some(target),
            Some(Meaning::Primitive(Primitive::ExplicitSpace)) => engine.name_ids.get(" ").copied(),
            Some(Meaning::Primitive(Primitive::Math(math_execution::Command::Choice))) => {
                engine.name_ids.get("mathchoice").copied()
            }
            // Outside a source math list these only name their operation.
            Some(Meaning::Primitive(Primitive::Math(command)))
                if !matches!(
                    command,
                    math_execution::Command::Nonscript | math_execution::Command::Eqno(_)
                ) =>
            {
                Some(id)
            }
            _ => None,
        };
        output.filter(|&id| !reserved(name) && !reserved(engine.name(id)))
    }

    fn executed(source: &str) -> Result<(Vec<TexToken>, SourceMap), String> {
        let mut engine = TexEngine::new(source);
        let mut tokens = Vec::new();
        while let Some(token) = engine
            .next_with_explicit_groups(true)
            .map_err(|error| error.message)?
        {
            tokens.push(token);
        }
        Ok((tokens, engine.into_source_map()))
    }

    fn check(source: &str) -> bool {
        let Some(plain) = tokenize(source) else {
            return false;
        };
        let (tokens, source_map) = executed(source).expect(source);
        assert_eq!(plain.tokens, tokens, "{source:?}");
        assert_eq!(
            format!("{:?}", plain.source_map),
            format!("{source_map:?}"),
            "{source:?}"
        );
        true
    }

    /// Regenerate with `LATECH_WRITE_BOOTSTRAP=1 cargo test -p latech-core --lib
    /// bootstrap_table`.
    #[test]
    fn bootstrap_table_matches_the_engine() {
        let engine = TexEngine::new("");
        let mut table = String::from(
            "//! Generated by `bootstrap_table_matches_the_engine`. Do not edit.\n\n\
             use super::EXECUTED;\n\n\
             #[rustfmt::skip]\n\
             pub(super) const BOOTSTRAP: &[(&str, u32)] = &[\n",
        );
        for (id, name) in (0..).zip(engine.source_map.names.iter()) {
            // A source can scan every one of them.
            assert_eq!(engine.name_ids.get(name.as_str()), Some(&id), "{name}");
            let returned = returned_by(&engine, id, name)
                .map_or_else(|| "EXECUTED".into(), |id| id.to_string());
            table += &format!("    ({name:?}, {returned}),\n");
        }
        table += "];\n";
        if std::env::var_os("LATECH_WRITE_BOOTSTRAP").is_some() {
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/tex/plain_math/bootstrap.rs"
            );
            std::fs::write(path, &table).unwrap();
        }
        assert!(
            table == include_str!("plain_math/bootstrap.rs"),
            "the engine's bootstrap names changed; run this test again with \
             LATECH_WRITE_BOOTSTRAP=1 to update src/tex/plain_math/bootstrap.rs"
        );
        assert!(engine.source_map.names.shares_storage(&bootstrap_names()));
    }

    #[test]
    fn plain_sources_match_execution() {
        for source in [
            "",
            "x",
            "  x  y\t z  ",
            r"\frac{a}{b}^2_{i+1}\,\unknown \unknown\other",
            "a\nb % comment {\n  c\r\n\\alpha\nd\r",
            r"\ x\ \  y~z",
            r"\alpha1\{\}\\[2pt]&\%\_\|",
            "é∑\\text{Größe}日\u{3000}x",
            r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)",
            "\\\tx\\\t\ty",
            r"\mathchoice{a}{b}{c}{d}\displaystyle\over",
            "x%",
            "\\alpha %\n%\n   %\ny",
            "^\\alpha^ ^x'",
            "\u{1}",
        ] {
            assert!(check(source), "{source:?} should not need execution");
        }
    }

    #[test]
    fn sources_that_execute_are_left_to_the_engine() {
        for source in [
            r"\def\a{b\par}\a",
            r"\edef\a{b}\a",
            r"{\def\a{b}\a}",
            "x\n\ny",
            " ",
            "{x",
            "x}",
            "$x$",
            "#",
            "^^41",
            r"\^^41",
            "\\",
            "x\\\n",
            r"\iffalse x\fi",
            r"\ifunknown",
            r"\par",
            r"\begingroup x\endgroup",
            r"\relax",
            "\\alphaé",
            "\0",
            "\u{7f}",
        ] {
            assert!(tokenize(source).is_none(), "{source:?}");
        }
    }

    #[test]
    fn every_bootstrap_name_and_byte_matches_execution() {
        let names = TexEngine::new("").source_map.names.clone();
        let mut plain = 0;
        for name in names.iter() {
            plain += usize::from(check(&format!("\\{name} x")));
        }
        assert!(plain > 500, "{plain}");
        for byte in 0..128_u8 {
            let ch = char::from(byte);
            for source in [
                format!("{ch}"),
                format!("a{ch}b"),
                format!("\\{ch}b {ch}"),
                format!("\\a{ch} b{ch}{ch}"),
                format!("{{a}}{ch}"),
            ] {
                check(&source);
            }
        }
    }

    #[test]
    fn simple_macros_match_execution() {
        for source in [
            r"\def\a{b}\a",
            r"\def\R{\mathbb{R}} x\in\R",
            "\\def\\half#1{\\frac{#1}{2}}\n\\half x+\\half{y+z}\\half  {\\half w}",
            r"\def\pair#1#2{\left(#1,#2\right)}\pair a{\pair{b}c}d",
            r"\def\unused#1#2{x}\unused{\alpha}{\new}\new",
            r"\def\a{}\def\b#1{#1#1}\b\a\b{}\b{ x }",
            r"\def\a{\b}\def\b{\c}\def\c{x}\a y\def\c{\z}\a",
            r"\def\alpha{\beta}\alpha^\alpha_{\alpha}",
            "\\def\\a#1#2#3#4#5#6#7#8#9{#9#8#7#6#5#4#3#2#1}\\a123456789",
            "\\def \\a { x % comment\n  y } \\a\\a z",
            r"\def\a#1{{#1}}\a{{x}}\a{\a y}",
            r"\def\a{##}x",
            r"\def\a#1{\b{#1}{#1}}\def\b#1#2{#2\sqrt{#1}}\a{\a{x}}",
            r"\def\{{x}\{ \def\ {y}\ z",
        ] {
            assert!(check(source), "{source:?} should not need execution");
        }
    }

    #[test]
    fn unusual_macros_are_left_to_the_engine() {
        for source in [
            r"\def\a#1.{x}\a b.",
            r"\def\a.{x}\a.",
            r"\def\a#1#{x}\a b{c}",
            r"\def\a#2{x}\a b",
            r"\def\a{##}\a",
            r"\def\a#1{\a{#1}}\a b",
            r"\def\a{\a}\a",
            r"\def\a#1{x}\a",
            r"\def\a#1{x}{\a}",
            r"\def\a#1{x}\a{b",
            r"\def\a{\def\b{x}}\a\b",
            r"\def~{x}~",
            r"\def\a",
            r"\def\a#1{#2}\a b",
            r"#\def\a{x}",
            r"\default x\relax",
        ] {
            assert!(tokenize(source).is_none(), "{source:?}");
        }
    }

    #[test]
    fn macros_with_every_bootstrap_name_match_execution() {
        let names = TexEngine::new("").source_map.names.clone();
        let mut plain = 0;
        for name in names.iter() {
            for source in [
                format!("\\def\\{name}{{y}}\\{name} x"),
                format!("\\def\\a{{\\{name} x}}z\\a"),
                format!("\\def\\a#1{{#1 x}}\\a\\{name} z"),
                format!("\\def\\a#1{{#1}}\\a{{\\{name}}}"),
                format!("\\def\\a{{\\{name}}}x"),
                format!("\\def\\a#1{{}}\\a\\{name}x"),
            ] {
                plain += usize::from(check(&source));
            }
        }
        assert!(plain > 4000, "{plain}");
    }

    #[test]
    fn random_macro_sources_match_execution() {
        const PARTS: [&str; 24] = [
            r"\a",
            r"\b",
            r"\c",
            r"\d ",
            "{",
            "}",
            "x",
            " ",
            r"\frac",
            "^",
            "_",
            "#1",
            "#2",
            "1",
            r"\def\a{",
            r"\def\b#1{",
            r"\def\c#1#2{",
            r"\def\d#1#2#3{",
            "{x}",
            "{\\alpha}",
            "\n",
            "%\n",
            r"\new",
            "&",
        ];
        let mut state = 0x9e37_79b9_u32;
        let mut next = |count: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % count
        };
        let mut plain = 0;
        for _ in 0..30_000 {
            let mut source = String::new();
            // Balanced definitions first, so that many sources stay valid.
            for (name, parameters) in [("a", 0), ("b", 1), ("c", 2), ("d", 3)] {
                if next(4) == 0 {
                    continue;
                }
                source += &format!("\\def\\{name}");
                for parameter in 1..=parameters {
                    source += &format!("#{parameter}");
                }
                source.push('{');
                for _ in 0..next(6) {
                    match next(4) {
                        0 if parameters > 0 => source += &format!("#{}", 1 + next(parameters)),
                        // Mostly call earlier macros, which cannot recurse.
                        1 => source += ["\\a ", "\\b x", "\\c{x}y"][next(parameters.max(1))],
                        _ => source += ["x", "{y}", "\\alpha ", " ", "\\new", "{\\a}"][next(6)],
                    }
                }
                source += ["}", "}\n", "} "][next(3)];
            }
            for _ in 0..next(9) {
                let common = if next(3) == 0 { PARTS.len() } else { 9 };
                source += PARTS[next(common)];
            }
            plain += usize::from(check(&source));
        }
        assert!(plain > 5_000, "{plain}");
    }
}
