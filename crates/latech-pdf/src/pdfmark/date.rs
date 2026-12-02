use super::text::decode_text_string;

pub(crate) struct PdfDate(Box<[u8]>);

impl PdfDate {
    pub(crate) fn new(bytes: &[u8], field: &str) -> Result<Self, String> {
        const MAX_DATE_CHARS: usize = b"D:YYYYMMDDHHmmSS+HH'mm'".len();
        if bytes.len() <= 2 * MAX_DATE_CHARS + 2 && is_pdf_date(&decode_text_string(bytes, field)?)
        {
            return Ok(Self(bytes.into()));
        }
        Err(format!("{field} requires a PDF date string"))
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

fn is_pdf_date(text: &str) -> bool {
    let Some(date) = text.strip_prefix("D:") else {
        return false;
    };
    let date = date.as_bytes();
    let end = date
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(date.len());
    if !(4..=14).contains(&end) || !end.is_multiple_of(2) {
        return false;
    }
    let (digits, zone) = date.split_at(end);
    let year = u16::from(digit_pair(&digits[..2])) * 100 + u16::from(digit_pair(&digits[2..4]));
    let mut fields = digits[4..].chunks_exact(2).map(digit_pair);
    let month = fields.next().unwrap_or(1);
    let day = fields.next().unwrap_or(1);
    let hours = fields.next().unwrap_or(0);
    let minutes = fields.next().unwrap_or(0);
    let seconds = fields.next().unwrap_or(0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => 0,
    };
    (1..=days).contains(&day)
        && hours < 24
        && minutes < 60
        && seconds < 60
        && (zone.is_empty() || (end == 14 && valid_zone(zone)))
}

fn valid_zone(zone: &[u8]) -> bool {
    let [indicator @ (b'+' | b'-' | b'Z'), offset @ ..] = zone else {
        return false;
    };
    // The pinned producer uses Adobe's older terminal apostrophe.
    let (hours, minutes) = match offset {
        [] => return true,
        [_, _] | [_, _, b'\''] => (&offset[..2], b"00".as_slice()),
        [_, _, b'\'', _, _] | [_, _, b'\'', _, _, b'\''] => (&offset[..2], &offset[3..5]),
        _ => return false,
    };
    if !hours.iter().chain(minutes).all(u8::is_ascii_digit) {
        return false;
    }
    let hours = digit_pair(hours);
    let minutes = digit_pair(minutes);
    hours < 24 && minutes < 60 && (*indicator != b'Z' || (hours == 0 && minutes == 0))
}

fn digit_pair(bytes: &[u8]) -> u8 {
    (bytes[0] - b'0') * 10 + (bytes[1] - b'0')
}
