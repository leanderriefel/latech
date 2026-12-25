//! Output text under construction, shared by the SVG, path and MathML writers.
use std::fmt;

/// Text kept as bytes, so that short digit runs need no validation of their own.
/// Finishing validates everything in one pass.
pub(crate) struct Text(Vec<u8>);

const PAIRS: [[u8; 2]; 100] = {
    let mut pairs = [[0; 2]; 100];
    let mut i = 0;
    while i < 100 {
        pairs[i] = [b'0' + (i / 10) as u8, b'0' + (i % 10) as u8];
        i += 1;
    }
    pairs
};

impl Text {
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }

    pub fn finish(self) -> String {
        String::from_utf8(self.0).expect("only whole characters are appended")
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline(always)]
    pub fn push_str(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }

    #[inline]
    pub fn push(&mut self, c: char) {
        if c.is_ascii() {
            self.0.push(c as u8);
        } else {
            self.push_str(c.encode_utf8(&mut [0; 4]));
        }
    }

    /// Repeats an earlier part of the text, given by character boundaries.
    pub fn repeat(&mut self, start: usize, end: usize) {
        self.0.extend_from_within(start..end);
    }

    /// Appends the first `length` bytes. Whole blocks copy without a call.
    #[inline(always)]
    fn push_block<const SIZE: usize>(&mut self, block: [u8; SIZE], length: usize) {
        let end = self.0.len() + length;
        self.0.extend_from_slice(&block);
        self.0.truncate(end);
    }

    #[inline]
    pub fn push_integer(&mut self, value: usize) {
        match value {
            0..10 => self.0.push(b'0' + value as u8),
            10..100 => self.0.extend_from_slice(&PAIRS[value]),
            100..10_000 => {
                let ([a, b], [c, d]) = (PAIRS[value / 100], PAIRS[value % 100]);
                if a == b'0' {
                    self.0.extend_from_slice(&[b, c, d]);
                } else {
                    self.0.extend_from_slice(&[a, b, c, d]);
                }
            }
            _ => {
                self.push_integer(value / 10_000);
                self.push_four(value % 10_000);
            }
        }
    }

    #[inline(always)]
    fn push_four(&mut self, value: usize) {
        let ([a, b], [c, d]) = (PAIRS[value / 100], PAIRS[value % 100]);
        self.0.extend_from_slice(&[a, b, c, d]);
    }

    /// Appends the same digits as `{:.DIGITS}`. Scaling a binary32 significand by
    /// 10^5 or 10^8 fits exactly in binary64. Rust's fixed precision display rounds
    /// ties to even and preserves negative zero.
    #[inline]
    pub fn push_decimal<const DIGITS: usize>(&mut self, value: f32) {
        const {
            assert!(DIGITS == 5 || DIGITS == 8);
        }
        // Adding 2^52 rounds to a whole number, with ties to even, and leaves
        // that number in the low bits.
        const UNIT: f64 = 4_503_599_627_370_496.0;
        let scaled = f64::from(value.abs()) * f64::from(10u32.pow(DIGITS as u32));
        // The negated comparison also catches NaN.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(scaled <= 4_294_967_000.0) {
            fmt::Write::write_fmt(self, format_args!("{value:.DIGITS$}"))
                .expect("writing to memory cannot fail");
            return;
        }
        let scaled = ((scaled + UNIT).to_bits() - UNIT.to_bits()) as u32;
        if value.is_sign_negative() {
            self.0.push(b'-');
        }
        let unit = 10u32.pow(DIGITS as u32);
        self.push_integer((scaled / unit) as usize);
        let rest = scaled % unit;
        let pair = |value: u32| PAIRS[(value % 100) as usize];
        if DIGITS == 5 {
            let ([a, b], [c, d]) = (pair(rest / 1000), pair(rest / 10));
            let last = b'0' + (rest % 10) as u8;
            self.push_block([b'.', a, b, c, d, last, 0, 0], 6);
        } else {
            let ([a, b], [c, d]) = (pair(rest / 1_000_000), pair(rest / 10_000));
            let ([e, f], [g, h]) = (pair(rest / 100), pair(rest));
            self.0.extend_from_slice(&[b'.', a, b, c, d, e, f, g, h]);
        }
    }

    /// Drops the zeros, and then the point, that end a decimal begun at `start`.
    pub fn shorten_decimal(&mut self, start: usize) {
        while self.0.ends_with(b"0") {
            self.0.pop();
        }
        if self.0.ends_with(b".") {
            self.0.pop();
        }
        if &self.0[start..] == b"-0" {
            self.0.truncate(start);
            self.0.push(b'0');
        }
    }
}

impl fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decimal<const DIGITS: usize>(value: f32) -> String {
        let mut output = Text::with_capacity(0);
        output.push_decimal::<DIGITS>(value);
        output.finish()
    }

    #[test]
    fn decimal_matches_standard_rounding_across_exponents() {
        for value in (0u32..=255)
            .flat_map(|exp| {
                [0, 1, 0x123456, 0x7fffff].map(|mantissa| f32::from_bits(exp << 23 | mantissa))
            })
            .chain([
                0.015625,
                0.046875,
                0.001953125,
                0.005859375,
                42949.67,
                42.94967,
                0.000005,
            ])
            .chain((0..20_000).map(|n| (n as f32 * 0.618_034).fract() * (n % 37) as f32))
        {
            for x in [value, -value, value.next_up(), value.next_down()] {
                assert_eq!(decimal::<5>(x), format!("{x:.5}"));
                assert_eq!(decimal::<8>(x), format!("{x:.8}"));
            }
        }
    }

    #[test]
    fn integer_matches_standard_display() {
        for value in (0..11_000).chain([65_535, 99_999, 100_000, 8_388_608, usize::MAX]) {
            let mut output = Text::with_capacity(0);
            output.push_integer(value);
            assert_eq!(output.finish(), value.to_string());
        }
    }

    #[test]
    fn characters_and_repeats_stay_valid() {
        let mut output = Text::with_capacity(0);
        for c in ['a', 'é', '√', '𝑥'] {
            output.push(c);
        }
        output.repeat(1, output.len());
        assert_eq!(output.finish(), "aé√𝑥é√𝑥");
    }
}
