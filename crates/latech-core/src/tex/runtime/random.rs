//! The fixed-point subtractive generator used by TeX's uniform-deviate primitives.

const FRACTION_ONE: i64 = 1 << 28;
const TABLE_SIZE: usize = 55;
const TABLE_LAG: usize = 31;
const SEED_STRIDE: usize = 21;

#[derive(Clone, Copy, Eq, PartialEq)]
enum SeedSource {
    Automatic,
    Explicit,
    // A later assignment cannot undo effects of an earlier read.
    AutomaticRead,
}

pub(super) struct JobRandom {
    seed: i64,
    source: std::cell::Cell<SeedSource>,
    fractions: Option<Box<Fractions>>,
}

impl JobRandom {
    pub(super) fn with_seed(seed: i64) -> Self {
        Self {
            seed,
            source: std::cell::Cell::new(SeedSource::Automatic),
            fractions: None,
        }
    }

    pub(super) fn clone_for_preamble(&self, fresh: impl FnOnce() -> Self) -> Option<Self> {
        match self.source.get() {
            SeedSource::Automatic => Some(fresh()),
            SeedSource::Explicit => Some(Self {
                seed: self.seed,
                source: self.source.clone(),
                fractions: self.fractions.clone(),
            }),
            SeedSource::AutomaticRead => None,
        }
    }

    pub(super) fn read_automatic_seed(&self) -> bool {
        self.source.get() == SeedSource::AutomaticRead
    }

    pub(super) fn seed(&self) -> i64 {
        if self.source.get() == SeedSource::Automatic {
            self.source.set(SeedSource::AutomaticRead);
        }
        self.seed
    }

    pub(super) fn reseed(&mut self, seed: i64) {
        if self.source.get() == SeedSource::Automatic {
            self.source.set(SeedSource::Explicit);
        }
        self.seed = seed.abs();
        if let Some(fractions) = &mut self.fractions {
            **fractions = Fractions::from_seed(self.seed);
        }
    }

    pub(super) fn uniform(&mut self, bound: i64) -> i64 {
        let seed = self.seed();
        let fraction = self
            .fractions
            .get_or_insert_with(|| Box::new(Fractions::from_seed(seed)))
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

#[derive(Clone)]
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

impl JobRandom {
    pub(super) fn encode(&self, w: &mut crate::tex::format_io::Encoder) -> Result<(), String> {
        match self.source.get() {
            SeedSource::Automatic => return w.bool(false),
            SeedSource::AutomaticRead => return Err("automatic random read".into()),
            SeedSource::Explicit => w.bool(true)?,
        }
        w.i64(self.seed)?;
        w.bool(self.fractions.is_some())?;
        if let Some(table) = &self.fractions {
            w.usize(table.remaining)?;
            for value in table.values {
                w.i64(value)?;
            }
        }
        Ok(())
    }

    pub(super) fn restore(
        &mut self,
        d: &mut crate::tex::format_io::Decoder<'_>,
    ) -> Result<(), String> {
        if !d.bool()? {
            return Ok(());
        }
        let seed = d.i64()?;
        if seed < 0 {
            return d.fail("invalid random seed");
        }
        self.reseed(seed);
        if d.bool()? {
            d.claim(size_of::<Fractions>())?;
            let mut table = Box::new(Fractions::from_seed(seed));
            table.remaining = d.usize()?;
            if table.remaining >= TABLE_SIZE {
                return d.fail("invalid random cursor");
            }
            for value in &mut table.values {
                *value = d.i64()?;
                if !(0..FRACTION_ONE).contains(value) {
                    return d.fail("invalid random fraction");
                }
            }
            self.fractions = Some(table);
        }
        Ok(())
    }
}
