use super::super::horizontal_space;

pub(super) fn alpha(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte >= 128
}

fn alnum(byte: u8) -> bool {
    alpha(byte) || byte.is_ascii_digit()
}

pub(super) fn group_end(value: &[u8], open: usize) -> (usize, usize) {
    let mut depth = 1;
    for (offset, &byte) in value[open + 1..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return (open + offset + 2, 0);
                }
            }
            _ => {}
        }
    }
    (value.len(), depth)
}

pub(super) fn control_end(value: &[u8], start: usize) -> usize {
    start
        + value[start..]
            .iter()
            .take_while(|&&byte| alpha(byte))
            .count()
}

fn foreign(control: &[u8]) -> bool {
    matches!(
        control,
        b"i" | b"j"
            | b"oe"
            | b"OE"
            | b"ae"
            | b"AE"
            | b"aa"
            | b"AA"
            | b"o"
            | b"O"
            | b"l"
            | b"L"
            | b"ss"
    )
}

pub(super) fn change_case(value: &[u8], mode: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mode = match mode {
        [mode @ (b't' | b'T' | b'l' | b'L' | b'u' | b'U')] => mode.to_ascii_lowercase(),
        _ => return Err("BST change.case$ requires a 't', 'l', or 'u' mode"),
    };
    let mut output = Vec::with_capacity(value.len());
    let mut cursor = 0;
    let mut colon = false;
    while let Some(&byte) = value.get(cursor) {
        let preserve =
            mode == b't' && (cursor == 0 || (colon && horizontal_space(value[cursor - 1])));
        if byte == b'{' {
            let (end, _) = group_end(value, cursor);
            let group = &value[cursor..end];
            if group.len() >= 4 && group[1] == b'\\' && !preserve {
                change_special(group, mode == b'u', &mut output);
            } else {
                output.extend_from_slice(group);
            }
            cursor = end;
            colon = false;
        } else {
            output.push(if preserve {
                byte
            } else if mode == b'u' {
                byte.to_ascii_uppercase()
            } else {
                byte.to_ascii_lowercase()
            });
            colon = byte == b':' || (colon && horizontal_space(byte));
            cursor += 1;
        }
    }
    Ok(output)
}

fn change_special(group: &[u8], upper: bool, output: &mut Vec<u8>) {
    let mut cursor = 0;
    while let Some(&byte) = group.get(cursor) {
        if byte != b'\\' {
            output.push(if upper {
                byte.to_ascii_uppercase()
            } else {
                byte.to_ascii_lowercase()
            });
            cursor += 1;
            continue;
        }
        let start = cursor + 1;
        let end = control_end(group, start);
        let control = &group[start..end];
        cursor = end;
        if upper && matches!(control, b"i" | b"j" | b"ss") {
            output.extend(control.iter().map(u8::to_ascii_uppercase));
            cursor += group[cursor..]
                .iter()
                .take_while(|&&byte| horizontal_space(byte))
                .count();
        } else if foreign(control) {
            output.push(b'\\');
            if upper {
                output.extend(control.iter().map(u8::to_ascii_uppercase));
            } else {
                output.extend(control.iter().map(u8::to_ascii_lowercase));
            }
        } else {
            output.extend_from_slice(&group[start - 1..end]);
        }
    }
}

pub(super) fn purify(value: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(value.len());
    let mut depth = 0usize;
    let mut cursor = 0;
    while let Some(&byte) = value.get(cursor) {
        if byte == b'{' && depth == 0 && value.get(cursor + 1) == Some(&b'\\') {
            let (end, _) = group_end(value, cursor);
            purify_special(&value[cursor + 1..end], &mut result);
            cursor = end;
            continue;
        }
        match byte {
            b'{' => depth += 1,
            b'}' if depth != 0 => depth -= 1,
            b'-' | b'~' => result.push(b' '),
            byte if horizontal_space(byte) => result.push(b' '),
            byte if alnum(byte) => result.push(byte),
            _ => {}
        }
        cursor += 1;
    }
    result
}

fn purify_special(group: &[u8], result: &mut Vec<u8>) {
    let mut cursor = 0;
    while let Some(&byte) = group.get(cursor) {
        if byte == b'\\' {
            let start = cursor + 1;
            cursor = control_end(group, start);
            let control = &group[start..cursor];
            if matches!(control, b"oe" | b"OE" | b"ae" | b"AE" | b"ss") {
                result.extend_from_slice(control);
            } else if foreign(control) {
                result.push(control[0]);
            }
        } else {
            if alnum(byte) {
                result.push(byte);
            }
            cursor += 1;
        }
    }
}

pub(super) fn substring(value: &[u8], start: i32, length: i32) -> &[u8] {
    if length <= 0 || start == 0 || start.unsigned_abs() as usize > value.len() {
        return b"";
    }
    let count = length as usize;
    if start > 0 {
        let start = start as usize - 1;
        &value[start..(start + count).min(value.len())]
    } else {
        let end = value.len() - start.unsigned_abs() as usize + 1;
        &value[end.saturating_sub(count)..end]
    }
}

pub(super) fn length(value: &[u8]) -> usize {
    scan_text(value, usize::MAX).1
}

pub(super) fn prefix(value: &[u8], count: i32) -> Vec<u8> {
    if count <= 0 {
        return Vec::new();
    }
    let (end, _, depth) = scan_text(value, count as usize);
    let mut text = value[..end].to_vec();
    text.resize(text.len() + depth, b'}');
    text
}

fn scan_text(value: &[u8], limit: usize) -> (usize, usize, usize) {
    let mut cursor = 0;
    let mut count = 0;
    let mut depth = 0usize;
    while cursor < value.len() && count < limit {
        match value[cursor] {
            b'{' if depth == 0 && value.get(cursor + 1) == Some(&b'\\') => {
                (cursor, depth) = group_end(value, cursor);
                count += 1;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => count += 1,
        }
        cursor += 1;
    }
    (cursor, count, depth)
}

pub(super) fn width(value: &[u8]) -> i32 {
    let mut cursor = 0;
    let mut depth = 0usize;
    let mut width = 0;
    while let Some(&byte) = value.get(cursor) {
        match byte {
            b'{' if depth == 0 && value.get(cursor + 1) == Some(&b'\\') => {
                let (end, _) = group_end(value, cursor);
                width += special_width(&value[cursor + 1..end]);
                cursor = end;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        width += char_width(byte);
        cursor += 1;
    }
    width
}

fn special_width(value: &[u8]) -> i32 {
    let mut cursor = 0;
    let mut width = 0;
    while let Some(&byte) = value.get(cursor) {
        if byte == b'\\' {
            let start = cursor + 1;
            cursor = control_end(value, start);
            let control = &value[start..cursor];
            width += match control {
                b"ss" => 500,
                b"ae" => 722,
                b"oe" => 778,
                b"AE" => 903,
                b"OE" => 1014,
                _ if foreign(control) => char_width(control[0]),
                _ => 0,
            };
            if control.is_empty() && cursor < value.len() {
                cursor += 1;
            }
            cursor += value[cursor..]
                .iter()
                .take_while(|&&byte| horizontal_space(byte))
                .count();
        } else {
            if !matches!(byte, b'{' | b'}') {
                width += char_width(byte);
            }
            cursor += 1;
        }
    }
    width
}

fn char_width(byte: u8) -> i32 {
    // BibTeX uses rounded cmr10 widths for the printable ASCII characters.
    const CMR10: &[u16] = &[
        278, 278, 500, 833, 500, 833, 778, 278, 389, 389, 500, 778, 278, 333, 278, 500, 500, 500,
        500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 278, 778, 472, 472, 778, 750, 708, 722,
        764, 681, 653, 785, 750, 361, 514, 778, 625, 917, 750, 778, 681, 778, 736, 556, 722, 750,
        750, 1028, 750, 750, 611, 278, 500, 278, 500, 278, 278, 500, 556, 444, 556, 444, 306, 500,
        556, 278, 306, 528, 278, 833, 556, 500, 556, 528, 392, 394, 389, 556, 528, 722, 528, 528,
        444, 500, 1000, 500, 500,
    ];
    byte.checked_sub(b' ')
        .and_then(|index| CMR10.get(usize::from(index)))
        .copied()
        .map_or(0, i32::from)
}
