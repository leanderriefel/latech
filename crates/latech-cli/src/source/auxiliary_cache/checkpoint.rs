use super::*;
use latech_core::TexPreamble;
use latech_host::PrefixInputs;

impl Cache {
    pub fn restore(
        &mut self,
        config: &Config,
        source: &InputSnapshot,
        init: &Initialized,
        clock: JobClock,
        files: &mut LocalFiles,
        timings: bool,
    ) -> Option<(TexPreamble, PrefixInputs)> {
        let mut fresh = files.clone();
        let (state, inputs, observations) =
            self.read_checkpoint(config, source, init, clock, &mut fresh, timings)?;
        self.prefix = Some(observations);
        self.restored = true;
        *files = fresh;
        Some((state, inputs))
    }

    pub(super) fn read_checkpoint(
        &self,
        config: &Config,
        source: &InputSnapshot,
        init: &Initialized,
        clock: JobClock,
        fresh: &mut LocalFiles,
        timings: bool,
    ) -> Option<(TexPreamble, PrefixInputs, Observations)> {
        let start = Instant::now();
        let bytes = self.checkpoint_store.as_ref()?.read()?;
        let mut reader = Reader(&bytes);
        let (obs, inputs) = observations::replay_prefix(fresh, &source.path, reader.bytes()?)?;
        let decode = Instant::now();
        let state = TexPreamble::restore_checkpoint(
            reader.0,
            &init.format,
            source,
            clock,
            config.limits.tokens?,
            |path| fresh.cached_binary(path),
        )
        .ok()?;
        if timings {
            eprintln!(
                "Preamble cache hit, validated in {:.2} ms, decoded in {:.2} ms",
                decode.duration_since(start).as_secs_f64() * 1000.,
                decode.elapsed().as_secs_f64() * 1000.
            );
        }
        Some((state, inputs, obs))
    }

    pub fn save_checkpoint(
        &self,
        state: &TexPreamble,
        init: &Initialized,
        timings: bool,
    ) -> Option<()> {
        if self.restored {
            return None;
        }
        let start = Instant::now();
        let store = self.checkpoint_store.as_ref()?;
        let mut record = Record::default();
        record.bytes(&self.prefix.as_ref()?.data.0)?;
        let bytes = state.checkpoint_bytes(&init.format).ok()?;
        store.save_checkpoint(&record.0, &bytes)?;
        if timings {
            eprintln!(
                "Preamble cache saved in {:.2} ms ({} bytes)",
                start.elapsed().as_secs_f64() * 1000.,
                record.0.len() + bytes.len()
            );
        }
        Some(())
    }
}
