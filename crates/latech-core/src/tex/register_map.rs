//! Maps over engine-assigned keys.
//!
//! Register numbers, interned names and characters span small, bounded
//! domains, so these maps do not need a keyed hash against chosen input.
//! Maps keyed by document text keep the standard hasher.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub(super) type RegisterMap<K, V> = HashMap<K, V, BuildHasherDefault<RegisterHasher>>;

#[derive(Default)]
pub(super) struct RegisterHasher(u64);

impl RegisterHasher {
    #[inline]
    fn mix(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(23) ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

impl Hasher for RegisterHasher {
    #[inline]
    fn finish(&self) -> u64 {
        // The table reads both ends of the hash. Multiplication only carries
        // entropy upward, so fold the high half into the low one.
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.mix(u64::from(byte));
        }
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }

    #[inline]
    fn write_isize(&mut self, value: isize) {
        self.mix(value as u64);
    }
}
