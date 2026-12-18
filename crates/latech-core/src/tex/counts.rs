//! Direct storage for low count registers and integer parameters, keeping the
//! sparse map only for high user registers and private slots.

use std::collections::HashMap;

const LOW_LEN: usize = 256;
const PARAM_BASE: u16 = 41000;
const PARAM_LEN: usize = 69;

const _: () =
    assert!((super::parameters::PDF_SUPPRESS_WARNING_DUP_DEST - PARAM_BASE) < PARAM_LEN as u16);

#[derive(Clone)]
pub(super) struct Counts {
    low: [i64; LOW_LEN],
    low_present: [u64; LOW_LEN / 64],
    params: [i64; PARAM_LEN],
    params_present: u128,
    sparse: HashMap<u16, i64>,
}

impl Default for Counts {
    fn default() -> Self {
        Self::new()
    }
}

impl Counts {
    pub(super) fn new() -> Self {
        Self {
            low: [0; LOW_LEN],
            low_present: [0; LOW_LEN / 64],
            params: [0; PARAM_LEN],
            params_present: 0,
            sparse: HashMap::new(),
        }
    }

    pub(super) fn from_map(map: HashMap<u16, i64>) -> Self {
        let mut counts = Self::new();
        for (index, value) in map {
            counts.insert(index, value);
        }
        counts
    }

    #[inline]
    pub(super) fn get(&self, index: &u16) -> Option<&i64> {
        let idx = *index;
        if (idx as usize) < LOW_LEN {
            let i = idx as usize;
            return ((self.low_present[i >> 6] & (1u64 << (i & 63))) != 0).then_some(&self.low[i]);
        }
        let param = idx.wrapping_sub(PARAM_BASE) as usize;
        if param < PARAM_LEN {
            return ((self.params_present & (1u128 << param)) != 0).then_some(&self.params[param]);
        }
        self.sparse.get(index)
    }

    #[inline]
    pub(super) fn contains_key(&self, index: &u16) -> bool {
        let idx = *index;
        if (idx as usize) < LOW_LEN {
            let i = idx as usize;
            return (self.low_present[i >> 6] & (1u64 << (i & 63))) != 0;
        }
        let param = idx.wrapping_sub(PARAM_BASE) as usize;
        if param < PARAM_LEN {
            return (self.params_present & (1u128 << param)) != 0;
        }
        self.sparse.contains_key(index)
    }

    #[inline]
    pub(super) fn insert(&mut self, index: u16, value: i64) -> Option<i64> {
        if (index as usize) < LOW_LEN {
            let i = index as usize;
            let mask = 1u64 << (i & 63);
            let was = (self.low_present[i >> 6] & mask) != 0;
            self.low_present[i >> 6] |= mask;
            let prev = std::mem::replace(&mut self.low[i], value);
            return was.then_some(prev);
        }
        let param = index.wrapping_sub(PARAM_BASE) as usize;
        if param < PARAM_LEN {
            let mask = 1u128 << param;
            let was = (self.params_present & mask) != 0;
            self.params_present |= mask;
            let prev = std::mem::replace(&mut self.params[param], value);
            return was.then_some(prev);
        }
        self.sparse.insert(index, value)
    }

    #[inline]
    pub(super) fn remove(&mut self, index: &u16) -> Option<i64> {
        let idx = *index;
        if (idx as usize) < LOW_LEN {
            let i = idx as usize;
            let mask = 1u64 << (i & 63);
            let was = (self.low_present[i >> 6] & mask) != 0;
            self.low_present[i >> 6] &= !mask;
            return was.then_some(self.low[i]);
        }
        let param = idx.wrapping_sub(PARAM_BASE) as usize;
        if param < PARAM_LEN {
            let mask = 1u128 << param;
            let was = (self.params_present & mask) != 0;
            self.params_present &= !mask;
            return was.then_some(self.params[param]);
        }
        self.sparse.remove(index)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u16, i64)> + '_ {
        let low = (0..LOW_LEN).filter_map(|i| {
            ((self.low_present[i >> 6] & (1u64 << (i & 63))) != 0)
                .then_some((i as u16, self.low[i]))
        });
        let params = (0..PARAM_LEN).filter_map(|i| {
            ((self.params_present & (1u128 << i)) != 0)
                .then_some((PARAM_BASE + i as u16, self.params[i]))
        });
        let sparse = self.sparse.iter().map(|(&k, &v)| (k, v));
        low.chain(params).chain(sparse)
    }
}

impl Extend<(u16, i64)> for Counts {
    fn extend<T: IntoIterator<Item = (u16, i64)>>(&mut self, iter: T) {
        for (index, value) in iter {
            self.insert(index, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_matches_hashmap_across_low_param_and_sparse_ranges() {
        let mut counts = Counts::new();
        let mut expected = HashMap::new();
        let keys = [
            0u16, 1, 63, 64, 127, 128, 255, 256, 500, 40020, 40999, 41000, 41022, 41045, 41047,
            41067, 41068, 41069, 65535,
        ];
        for (step, &k) in keys.iter().enumerate() {
            let v = (step as i64) * 17 - 100;
            assert_eq!(counts.get(&k), expected.get(&k));
            assert_eq!(counts.contains_key(&k), expected.contains_key(&k));
            assert_eq!(counts.insert(k, v), expected.insert(k, v));
            assert_eq!(counts.get(&k), expected.get(&k));
            assert_eq!(counts.contains_key(&k), expected.contains_key(&k));
        }
        for &k in &keys {
            let v = i64::from(k) * 3;
            assert_eq!(counts.insert(k, v), expected.insert(k, v));
        }
        for &k in keys.iter().step_by(2) {
            assert_eq!(counts.remove(&k), expected.remove(&k));
            assert_eq!(counts.get(&k), None);
            assert!(!counts.contains_key(&k));
            assert_eq!(counts.remove(&k), None);
        }
        let mut got: Vec<_> = counts.iter().collect();
        got.sort_unstable();
        let mut want: Vec<_> = expected.iter().map(|(&k, &v)| (k, v)).collect();
        want.sort_unstable();
        assert_eq!(got, want);
    }
}
