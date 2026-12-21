//! BibTeX name-list parsing and BibLaTeX name-part presentation.

#[derive(Debug, Clone, Default)]
pub(super) struct Name {
    pub family: String,
    pub given: String,
    pub prefix: String,
    pub suffix: String,
    pub familyi: String,
    pub giveni: String,
    pub prefixi: String,
    pub suffixi: String,
    pub hash: String,
}

#[derive(Debug, Clone, Default)]
pub(super) struct NameList {
    pub names: Vec<Name>,
    pub more: bool,
    pub hash: String,
}

impl NameList {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

pub(super) fn split_name_pieces(raw: &str) -> Vec<String> {
    split_and(raw)
}

pub(super) fn parse_name_piece(piece: &str) -> Option<Name> {
    let piece = piece.trim();
    if piece.is_empty() {
        return None;
    }
    let name = parse_name(piece);
    (!name.family.is_empty() || !name.given.is_empty() || !name.prefix.is_empty()).then_some(name)
}

pub(super) fn finalize_name_list(names: Vec<Name>, more: bool) -> NameList {
    let mut key = String::new();
    for name in &names {
        key.push_str(&name.family);
        key.push('\u{1f}');
        key.push_str(&name.given);
        key.push('\u{1f}');
        key.push_str(&name.prefix);
        key.push('\u{1f}');
        key.push_str(&name.suffix);
        key.push('\u{1e}');
    }
    if more {
        key.push_str("others");
    }
    let hash = hash_hex(key.as_bytes());
    NameList { names, more, hash }
}

pub(super) fn recompute_name_list(list: &mut NameList) {
    let names = std::mem::take(&mut list.names);
    *list = finalize_name_list(names, list.more);
}

fn parse_name(raw: &str) -> Name {
    let pieces = split_top_level(raw, b',');
    let (given_raw, prefix_raw, family_raw, suffix_raw) = match pieces.len() {
        0 | 1 => {
            let tokens = top_level_tokens(raw);
            if tokens.len() <= 1 {
                (
                    String::new(),
                    String::new(),
                    raw.trim().to_owned(),
                    String::new(),
                )
            } else {
                let lowercase: Vec<usize> = tokens
                    .iter()
                    .enumerate()
                    .filter(|(index, token)| *index + 1 < tokens.len() && starts_lowercase(token))
                    .map(|(index, _)| index)
                    .collect();
                if let (Some(&first), Some(&last)) = (lowercase.first(), lowercase.last()) {
                    let given = tokens[..first].join(" ");
                    let prefix = tokens[first..=last].join(" ");
                    let family = tokens[last + 1..].join(" ");
                    (given, prefix, family, String::new())
                } else {
                    let last = tokens.len() - 1;
                    (
                        tokens[..last].join(" "),
                        String::new(),
                        tokens[last].clone(),
                        String::new(),
                    )
                }
            }
        }
        2 => {
            let (prefix, family) = split_von_last(pieces[0].trim());
            (pieces[1].trim().to_owned(), prefix, family, String::new())
        }
        _ => {
            let (prefix, family) = split_von_last(pieces[0].trim());
            (
                pieces[2].trim().to_owned(),
                prefix,
                family,
                pieces[1].trim().to_owned(),
            )
        }
    };
    let family = clean_part(&family_raw);
    let given = clean_part(&given_raw);
    let prefix = clean_part(&prefix_raw);
    let suffix = clean_part(&suffix_raw);
    let familyi = initials_for(&family_raw, &family);
    let giveni = initials_for(&given_raw, &given);
    let prefixi = initials_for(&prefix_raw, &prefix);
    let suffixi = initials_for(&suffix_raw, &suffix);
    let mut hash_key = String::new();
    for part in [&family, &given, &prefix, &suffix] {
        hash_key.push_str(part);
        hash_key.push('\u{1f}');
    }
    let hash = hash_hex(hash_key.as_bytes());
    Name {
        family,
        given,
        prefix,
        suffix,
        familyi,
        giveni,
        prefixi,
        suffixi,
        hash,
    }
}

fn split_von_last(raw: &str) -> (String, String) {
    let tokens = top_level_tokens(raw);
    if tokens.len() <= 1 {
        return (String::new(), raw.trim().to_owned());
    }
    if !starts_lowercase(&tokens[0]) {
        return (String::new(), tokens.join(" "));
    }
    let mut split = 0;
    while split + 1 < tokens.len() && starts_lowercase(&tokens[split]) {
        split += 1;
    }
    // If every token starts lowercase, keep the final token as the family name.
    if split == tokens.len() {
        split = tokens.len() - 1;
    }
    (tokens[..split].join(" "), tokens[split..].join(" "))
}

/// Convert a name part to BibLaTeX's presentation form. Whitespace outside
/// braces becomes `\bibnamedelima`; protected brace groups keep their spaces.
fn clean_part(raw: &str) -> String {
    let raw = raw.trim();
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0usize;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            depth += 1;
            out.push(ch);
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            out.push(ch);
        } else if depth == 0 && ch.is_whitespace() {
            while chars.peek().is_some_and(|next| next.is_whitespace()) {
                chars.next();
            }
            if !out.is_empty() && !out.ends_with("\\bibnamedelima ") {
                out.push_str("\\bibnamedelima ");
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

fn initials_for(raw: &str, cleaned: &str) -> String {
    if raw.trim().is_empty() || cleaned.is_empty() {
        return String::new();
    }
    let source = raw.trim();
    if is_brace_wrapped(source) {
        let Some(initial) = first_letter(source) else {
            return String::new();
        };
        return format!("{initial}\\bibinitperiod");
    }
    let mut words: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let bytes = source.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let ch = source[index..].chars().next().unwrap();
        let len = ch.len_utf8();
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && (ch.is_whitespace() || is_dash(ch)) {
            if start < index {
                words.push(&source[start..index]);
            }
            start = index + len;
        }
        index += len;
    }
    if start < source.len() {
        words.push(&source[start..]);
    }
    let mut initials = Vec::new();
    for word in words {
        if let Some(letter) = first_letter(word) {
            initials.push(letter);
        }
    }
    if initials.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (index, initial) in initials.iter().enumerate() {
        if index != 0 {
            out.push_str("\\bibinitperiod\\bibinitdelim ");
        }
        out.push(*initial);
    }
    out.push_str("\\bibinitperiod");
    out
}

pub(super) fn first_letter(text: &str) -> Option<char> {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some(next) if next.is_ascii_alphabetic() => {
                    while chars.peek().is_some_and(|next| next.is_ascii_alphabetic()) {
                        chars.next();
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else if ch.is_alphabetic() {
            return Some(ch);
        }
    }
    None
}

fn is_dash(ch: char) -> bool {
    matches!(
        ch,
        '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}'
    )
}

fn starts_lowercase(token: &str) -> bool {
    first_letter(token).is_some_and(|ch| ch.is_lowercase())
}

fn is_brace_wrapped(text: &str) -> bool {
    if !text.starts_with('{') || !text.ends_with('}') {
        return false;
    }
    let mut depth = 0i32;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 && index + 1 != text.len() {
                return false;
            }
        } else if ch == '\\' {
            chars.next();
        }
    }
    depth == 0
}

fn split_and(text: &str) -> Vec<String> {
    let tokens = top_level_token_ranges(text);
    let mut pieces = Vec::new();
    let mut start = 0usize;
    for (begin, end) in tokens {
        if text[begin..end].eq_ignore_ascii_case("and") {
            pieces.push(text[start..begin].trim().to_owned());
            start = end;
        }
    }
    pieces.push(text[start..].trim().to_owned());
    pieces
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect()
}

fn split_top_level(text: &str, separator: u8) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && ch as u32 == u32::from(separator) => {
                out.push(text[start..index].to_owned());
                start = index + 1;
            }
            _ => {}
        }
    }
    if start <= text.len() {
        out.push(text[start..].to_owned());
    }
    out
}

fn top_level_tokens(text: &str) -> Vec<String> {
    top_level_token_ranges(text)
        .into_iter()
        .map(|(start, end)| text[start..end].to_owned())
        .collect()
}

fn top_level_token_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (index, ch) in text.char_indices() {
        match ch {
            '{' => {
                start.get_or_insert(index);
                depth += 1;
            }
            '}' => {
                start.get_or_insert(index);
                depth = (depth - 1).max(0);
            }
            _ if depth == 0 && ch.is_whitespace() => {
                if let Some(begin) = start.take() {
                    out.push((begin, index));
                }
            }
            _ => {
                start.get_or_insert(index);
            }
        }
    }
    if let Some(begin) = start {
        out.push((begin, text.len()));
    }
    out
}

pub(super) fn hash_hex(bytes: &[u8]) -> String {
    fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash
    }
    let first = fnv(0xcbf29ce484222325, bytes);
    let second = fnv(0x84222325cbf29ce4, bytes).rotate_left(17) ^ fnv(0x9e3779b97f4a7c15, bytes);
    format!("{first:016x}{second:016x}")
}
