//! The fixed-point subtractive generator used by TeX's uniform-deviate primitives.

const FRACTION_ONE: i64 = 1 << 28;
const TABLE_SIZE: usize = 55;
const TABLE_LAG: usize = 31;
const SEED_STRIDE: usize = 21;

pub(super) struct JobRandom {
    seed: i64,
    fractions: Option<Box<Fractions>>,
}

impl JobRandom {
    pub(super) fn with_seed(seed: i64) -> Self {
        Self {
            seed,
            fractions: None,
        }
    }

    pub(super) fn seed(&self) -> i64 {
        self.seed
    }

    pub(super) fn reseed(&mut self, seed: i64) {
        self.seed = seed.abs();
        if let Some(fractions) = &mut self.fractions {
            **fractions = Fractions::from_seed(self.seed);
        }
    }

    pub(super) fn uniform(&mut self, bound: i64) -> i64 {
        let fraction = self
            .fractions
            .get_or_insert_with(|| Box::new(Fractions::from_seed(self.seed)))
            .draw();
        let limit = bound.abs();
        let rounded = (fraction * limit + FRACTION_ONE / 2) / FRACTION_ONE;
        // The two half-probability endpoints together have the weight of an interior result.
        if rounded == limit {
            0
        } else {
            rounded * bound.signum()
        }
    }
}

struct Fractions {
    values: [i64; TABLE_SIZE],
    remaining: usize,
}

impl Fractions {
    fn from_seed(mut seed: i64) -> Self {
        while seed >= FRACTION_ONE {
            seed /= 2;
        }
        let mut state = Self {
            values: [0; TABLE_SIZE],
            // Seeding leaves the last entry current. The first draw steps past it.
            remaining: TABLE_SIZE - 1,
        };
        let mut pair = (1, seed);
        for slot in (0..TABLE_SIZE).map(|index| (index * SEED_STRIDE) % TABLE_SIZE) {
            state.values[slot] = pair.0;
            pair = ((pair.1 - pair.0).rem_euclid(FRACTION_ONE), pair.0);
        }
        for _ in 0..3 {
            state.refresh();
        }
        state
    }

    fn draw(&mut self) -> i64 {
        if self.remaining == 0 {
            self.refresh();
            self.remaining = TABLE_SIZE;
        }
        self.remaining -= 1;
        self.values[self.remaining]
    }

    fn refresh(&mut self) {
        for index in 0..TABLE_SIZE {
            let lagged = (index + TABLE_LAG) % TABLE_SIZE;
            self.values[index] =
                (self.values[index] - self.values[lagged]).rem_euclid(FRACTION_ONE);
        }
    }
}
