//! Decimal conversion retained by the original WASM request ABI.
//!
//! The owned JSON codec preserves exact lexemes. The bridge historically kept
//! a u64 prefix, truncated further digits, and rounded the prefix and decimal
//! scaling separately. Correctly rounding the entire lexeme changes some f32
//! raster settings and the overflow boundary. This consumer-only adapter keeps
//! those observable decisions; it does not change the JSON codec's numbers.

use latech_json::Value;

pub(super) fn as_f64(value: &Value) -> Option<f64> {
    parse_validated(value.as_number()?.as_str())
}

/// The caller first validates this complete number through the native codec.
/// Work is linear in that lexeme's bytes and uses constant additional storage.
pub(super) fn parse_validated(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let negative = bytes.first() == Some(&b'-');
    let mut cursor = usize::from(negative);
    let mut prefix = 0_u64;
    let mut scale = 0_i32;
    let mut truncated = false;
    let integer_start = cursor;
    while let Some(&digit @ b'0'..=b'9') = bytes.get(cursor) {
        cursor += 1;
        if !truncated {
            if let Some(next) = append_digit(prefix, digit) {
                prefix = next;
                continue;
            }
            truncated = true;
        }
        // Discarding an integer digit still shifts the retained prefix.
        scale = scale.checked_add(1)?;
    }
    if cursor == integer_start {
        return None;
    }
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        // Integer overflow discards that integer's remaining digits only. The
        // retained prefix may still fit a smaller following fractional digit.
        truncated = false;
        let fractional_start = cursor;
        while let Some(&digit @ b'0'..=b'9') = bytes.get(cursor) {
            cursor += 1;
            if !truncated {
                if let Some(next) = append_digit(prefix, digit) {
                    prefix = next;
                    scale = scale.checked_sub(1)?;
                } else {
                    // The retained fraction's scale no longer changes when
                    // additional fractional digits cannot fit in its prefix.
                    truncated = true;
                }
            }
        }
        if cursor == fractional_start {
            return None;
        }
    }
    if matches!(bytes.get(cursor), Some(b'e' | b'E')) {
        cursor += 1;
        let exponent_negative = bytes.get(cursor) == Some(&b'-');
        if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        let exponent_start = cursor;
        let mut exponent = Some(0_i32);
        while let Some(&digit @ b'0'..=b'9') = bytes.get(cursor) {
            cursor += 1;
            exponent = exponent
                .and_then(|value| value.checked_mul(10)?.checked_add(i32::from(digit - b'0')));
        }
        if cursor == exponent_start || cursor != bytes.len() {
            return None;
        }
        let Some(exponent) = exponent else {
            return if exponent_negative || prefix == 0 {
                Some(signed(0.0, negative))
            } else {
                None
            };
        };
        scale = if exponent_negative {
            scale.saturating_sub(exponent)
        } else {
            scale.saturating_add(exponent)
        };
    }
    if cursor != bytes.len() {
        return None;
    }
    let mut value = prefix as f64;
    if scale > 308 {
        return (prefix == 0).then_some(signed(0.0, negative));
    }
    // Scaling a small nonzero prefix down in 308-decade steps preserves the
    // original subnormal rounding. A u64 prefix reaches zero in at most two.
    while scale < -308 && value != 0.0 {
        value /= 1e308;
        scale += 308;
    }
    if scale >= -308 {
        let power = decimal_power(scale.unsigned_abs())?;
        value = if scale < 0 {
            value / power
        } else {
            value * power
        };
    }
    value.is_finite().then_some(signed(value, negative))
}

fn append_digit(prefix: u64, digit: u8) -> Option<u64> {
    prefix.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
}

fn signed(value: f64, negative: bool) -> f64 {
    if negative { -value } else { value }
}

fn decimal_power(exponent: u32) -> Option<f64> {
    if exponent > 308 {
        return None;
    }
    // Parse only one of the 309 short exact mathematical powers. Forming the
    // decimal token avoids the extra rounding of repeated multiplication or
    // exponentiation, without copying a dependency's floating-point table.
    let mut token = [b'1', b'e', b'0', b'0', b'0'];
    let mut end = 2;
    if exponent >= 100 {
        token[end] = b'0' + (exponent / 100) as u8;
        end += 1;
    }
    if exponent >= 10 {
        token[end] = b'0' + (exponent / 10 % 10) as u8;
        end += 1;
    }
    token[end] = b'0' + (exponent % 10) as u8;
    end += 1;
    std::str::from_utf8(&token[..end]).ok()?.parse().ok()
}
