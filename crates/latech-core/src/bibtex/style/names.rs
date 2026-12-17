use std::ops::Range;

use super::{
    super::{horizontal_space, show},
    MAX_STYLE_STRING_BYTES,
    text::{alpha, control_end, group_end},
};

struct NameList<'a>(&'a [u8]);

impl<'a> Iterator for NameList<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.0;
        if value.is_empty() {
            return None;
        }
        let mut cursor = 0;
        while cursor < value.len() {
            if value[cursor] == b'{' {
                cursor = group_end(value, cursor).0;
                continue;
            }
            if matches!(value[cursor], b'a' | b'A')
                && cursor > 0
                && cursor + 3 < value.len()
                && horizontal_space(value[cursor - 1])
                && horizontal_space(value[cursor + 3])
                && value[cursor + 1..cursor + 3].eq_ignore_ascii_case(b"nd")
            {
                self.0 = &value[cursor + 3..];
                return Some(&value[..cursor]);
            }
            cursor += 1;
        }
        self.0 = b"";
        Some(value)
    }
}

pub(super) fn num_names(value: &[u8]) -> usize {
    NameList(value).count()
}

struct Word<'a> {
    text: &'a [u8],
    separator: u8,
}

struct Name<'a> {
    words: Vec<Word<'a>>,
    first: Range<usize>,
    von: Range<usize>,
    last: Range<usize>,
    junior: Range<usize>,
}

enum NameSyntaxError {
    TrailingComma,
    TooManyCommas,
}

impl<'a> Name<'a> {
    fn parse(value: &'a [u8]) -> Result<Self, NameSyntaxError> {
        let end = value
            .iter()
            .rposition(|&byte| !separator(byte))
            .map_or(0, |last| last + 1);
        let value = &value[..end];
        if value.ends_with(b",") {
            return Err(NameSyntaxError::TrailingComma);
        }
        let mut words = Vec::new();
        let mut first_comma = None;
        let mut second_comma = None;
        let mut cursor = 0;
        let mut previous_separator = None;
        while let Some(&byte) = value.get(cursor) {
            if byte == b',' {
                if first_comma.is_none() {
                    first_comma = Some(words.len());
                } else if second_comma.is_none() {
                    second_comma = Some(words.len());
                } else {
                    return Err(NameSyntaxError::TooManyCommas);
                }
                previous_separator = Some(b',');
                cursor += 1;
            } else if separator(byte) {
                previous_separator.get_or_insert(byte);
                cursor += 1;
            } else {
                let start = cursor;
                while let Some(&byte) = value.get(cursor) {
                    if byte == b'{' {
                        cursor = group_end(value, cursor).0;
                    } else if byte == b',' || separator(byte) {
                        break;
                    } else {
                        cursor += 1;
                    }
                }
                words.push(Word {
                    text: &value[start..cursor],
                    separator: previous_separator.take().unwrap_or(b' '),
                });
            }
        }

        let words_end = words.len();
        let last_end = first_comma.unwrap_or(words_end);
        let junior_end = second_comma.unwrap_or(last_end);
        let before_last = last_end.saturating_sub(1);
        let (first, von_start, last_start) = if first_comma.is_none() {
            if let Some(von) = words[..before_last]
                .iter()
                .position(|word| lowercase(word.text))
            {
                let last = last_start(&words, von, before_last);
                (0..von, von, last)
            } else {
                let mut last = before_last;
                while last > 0 && words[last].separator == b'-' {
                    last -= 1;
                }
                (0..last, last, last)
            }
        } else {
            (junior_end..words_end, 0, last_start(&words, 0, before_last))
        };
        Ok(Self {
            words,
            first,
            von: von_start..last_start,
            last: last_start..last_end,
            junior: last_end..junior_end,
        })
    }

    fn component(&self, part: u8) -> Option<&[Word<'a>]> {
        let range = match part {
            b'f' => &self.first,
            b'v' => &self.von,
            b'l' => &self.last,
            b'j' => &self.junior,
            _ => return None,
        };
        Some(&self.words[range.clone()])
    }
}

fn last_start(words: &[Word<'_>], von_start: usize, before_last: usize) -> usize {
    words[von_start..before_last]
        .iter()
        .rposition(|word| lowercase(word.text))
        .map_or(von_start, |index| von_start + index + 1)
}

fn separator(byte: u8) -> bool {
    horizontal_space(byte) || matches!(byte, b'-' | b'~')
}

fn lowercase(value: &[u8]) -> bool {
    let mut cursor = 0;
    while let Some(&byte) = value.get(cursor) {
        if byte.is_ascii_alphabetic() {
            return byte.is_ascii_lowercase();
        }
        if byte == b'{' {
            let (end, _) = group_end(value, cursor);
            if end - cursor >= 4 && value[cursor + 1] == b'\\' {
                let start = cursor + 2;
                let control_end = control_end(value, start).min(end);
                return match &value[start..control_end] {
                    b"oe" | b"ae" | b"aa" | b"o" | b"l" | b"i" | b"j" | b"ss" => true,
                    b"OE" | b"AE" | b"AA" | b"O" | b"L" => false,
                    _ => value[control_end..end]
                        .iter()
                        .find(|byte| byte.is_ascii_alphabetic())
                        .is_some_and(u8::is_ascii_lowercase),
                };
            }
            cursor = end;
        } else {
            cursor += 1;
        }
    }
    false
}

pub(super) fn format_name(value: &[u8], index: i32, format: &[u8]) -> Result<Vec<u8>, String> {
    if index < 1 {
        return Err("BST format.name$ requires a positive name index".into());
    }
    let raw = NameList(value)
        .nth(index as usize - 1)
        .ok_or("BST format.name$ index exceeds the name list")?;
    let name = Name::parse(raw).map_err(|error| {
        let names = show(value);
        match error {
            NameSyntaxError::TrailingComma => {
                format!("Name {index} in {names:?} has a comma at the end")
            }
            NameSyntaxError::TooManyCommas => {
                format!("Too many commas in name {index} of {names:?}")
            }
        }
    })?;
    let mut result = Vec::with_capacity(raw.len().min(64));
    let mut cursor = 0;
    while let Some(&byte) = format.get(cursor) {
        match byte {
            b'{' => {
                let (end, remaining) = group_end(format, cursor);
                if remaining != 0 {
                    return Err("unbalanced name format in BST format.name$".into());
                }
                format_component(&name, &format[cursor + 1..end - 1], &mut result)?;
                cursor = end;
            }
            b'}' => return Err("unbalanced name format in BST format.name$".into()),
            byte => {
                append(&mut result, &[byte])?;
                cursor += 1;
            }
        }
    }
    Ok(result)
}

fn format_component(
    name: &Name<'_>,
    format: &[u8],
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    let start = result.len();
    let mut cursor = 0;
    let mut component = None;
    while let Some(&byte) = format.get(cursor) {
        if byte == b'{' {
            cursor = group_end(format, cursor).0;
        } else if alpha(byte) {
            let part = byte.to_ascii_lowercase();
            if component.is_some() {
                return Err("BST name format group contains multiple part letters");
            }
            let words = name
                .component(part)
                .ok_or("unknown part letter in BST name format")?;
            let doubled = format
                .get(cursor + 1)
                .is_some_and(|byte| byte.to_ascii_lowercase() == part);
            component = Some((cursor, doubled, words));
            cursor += if doubled { 2 } else { 1 };
        } else {
            cursor += 1;
        }
    }
    if let Some((at, full, words)) = component {
        if words.is_empty() {
            return Ok(());
        }
        append(result, &format[..at])?;
        let mut suffix = at + if full { 2 } else { 1 };
        let between = if format.get(suffix) == Some(&b'{') {
            let end = group_end(format, suffix).0;
            let between = &format[suffix + 1..end - 1];
            suffix = end;
            Some(between)
        } else {
            None
        };
        format_words(words, full, between, start, result)?;
        append(result, &format[suffix..])?;
    } else {
        append(result, format)?;
    }
    if result.last() == Some(&b'~') {
        result.pop();
        if result.last() != Some(&b'~') {
            let tie = if result.len() >= start && long(&result[start..]) {
                b' '
            } else {
                b'~'
            };
            append(result, &[tie])?;
        }
    }
    Ok(())
}

fn format_words(
    words: &[Word<'_>],
    full: bool,
    between: Option<&[u8]>,
    start: usize,
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    for (index, word) in words.iter().enumerate() {
        if index != 0 {
            if let Some(between) = between {
                append(result, between)?;
            } else {
                if !full {
                    append(result, b".")?;
                }
                let space = match word.separator {
                    b'-' | b'~' => word.separator,
                    _ if index + 1 == words.len() || !long(&result[start..]) => b'~',
                    _ => b' ',
                };
                append(result, &[space])?;
            }
        }
        append(result, if full { word.text } else { initial(word.text) })?;
    }
    Ok(())
}

fn initial(word: &[u8]) -> &[u8] {
    for (index, &byte) in word.iter().enumerate() {
        if alpha(byte) {
            return &word[index..index + 1];
        }
        if byte == b'{' && word.get(index + 1) == Some(&b'\\') {
            return &word[index..group_end(word, index).0];
        }
    }
    b""
}

fn long(value: &[u8]) -> bool {
    let mut cursor = 0;
    let mut count = 0;
    let mut depth = 0usize;
    while cursor < value.len() && count < 3 {
        match value[cursor] {
            b'{' if depth == 0 && value.get(cursor + 1) == Some(&b'\\') => {
                (cursor, depth) = group_end(value, cursor);
                count += 1;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        cursor += 1;
        count += 1;
    }
    count == 3
}

fn append(result: &mut Vec<u8>, value: &[u8]) -> Result<(), &'static str> {
    if value.len() > MAX_STYLE_STRING_BYTES - result.len() {
        return Err("BST formatted name exceeds the string size limit");
    }
    result.extend_from_slice(value);
    Ok(())
}
