//! An entry proves how a clean build reached the inputs of its last pass.
//! Replay host calls and publication checks for each intermediate overlay,
//! then execute and paint the final pass with a private provider.

mod checkpoint;
mod observations;
mod rehearsal;
mod result;
mod sha256;
mod store;

use super::{Config, Initialized, Passes, Target, include_initialization};
use latech_core::{
    BinarySource, GeneratedFile, InputProvider, InputSnapshot, JobClock, Origin, SourceFile,
    SourceMap, Span, TexFormat,
};
use latech_host::{LocalFiles, ValidatedOutputs};
use latech_pdf::{SourceBackend, SourceExecution, SourcePaint, execute_source, paint_source};
use observations::{Observations, Trace, replay};
pub(super) use rehearsal::{Forecasts, Rehearsals, Settled};
pub(super) use result::Results;
use sha256::digest;
use std::{cell::RefCell, env, ffi::OsStr, path::Path, time::Instant};
use store::{Kind, Reader, Record, Store};

#[derive(Default)]
pub(super) struct BibInputs(Option<Record>);
impl BibInputs {
    pub fn recording() -> Self {
        Self(Some(Record::default()))
    }
    pub fn input(&mut self, name: &OsStr, path: &Path, data: &[u8]) {
        self.0 = self.0.take().and_then(|mut log| {
            log.bytes(name.as_encoded_bytes())?;
            log.bytes(path.as_os_str().as_encoded_bytes())?;
            log.content(data)?;
            Some(log)
        });
    }
    pub fn bytes(&self) -> Option<&[u8]> {
        Some(&self.0.as_ref()?.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CreationDate {
    Unread,
    Startup([u8; 32]),
    Exact,
}

#[derive(Clone, Copy)]
pub(super) struct Timestamp {
    date: CreationDate,
    registers: [Option<i64>; 4],
}

impl Timestamp {
    pub(super) fn of(engine: &latech_core::TexEngine<'_>) -> Self {
        let date = if let Some(date) = engine.unobserved_startup_date() {
            CreationDate::Startup(digest(date.as_bytes()))
        } else if engine.read_creation_date() {
            CreationDate::Exact
        } else {
            CreationDate::Unread
        };
        Self {
            date,
            registers: engine.observed_clock_registers(),
        }
    }

    pub(super) fn combine(self, other: Self) -> Self {
        Self {
            date: if self.date == other.date {
                self.date
            } else {
                CreationDate::Exact
            },
            registers: std::array::from_fn(|i| self.registers[i].or(other.registers[i])),
        }
    }
}

pub(super) struct Cache {
    store: Store,
    checkpoint_store: Option<Store>,
    restored: bool,
    history: Record,
    prefix: Option<Observations>,
    timestamp: [u8; 32],
    dependency: Option<Timestamp>,
}

pub(super) struct Hit<'a> {
    pub number: usize,
    pub provider: LocalFiles,
    pub passes: Passes<'a>,
    pub job: SourceExecution,
    pub painted: SourcePaint,
    pub outputs: ValidatedOutputs,
    pub render_started: Option<Instant>,
    /// Clock reads of every pass that led here.
    pub dependency: Timestamp,
}

impl Cache {
    pub fn open(
        config: &Config,
        source: &InputSnapshot,
        init: Option<&Initialized>,
        clock: Option<JobClock>,
    ) -> Option<Self> {
        if !cfg!(target_os = "linux")
            || !config.build
            || config.fresh
            || config.interaction.is_some()
            || config.passes.bibtex
            || config.passes.biber
            || env::var_os("LATECH_BUILD_CACHE")? != "1"
            || !matches!(&config.target, Target::Pdf(p) if matches!(p.backend, SourceBackend::Native))
        {
            return None;
        }
        let root = crate::texmf::cache_root()?;
        let init = init?;
        let (format, size) = init.format_input.as_ref()?;
        let clock = clock?;
        let mut key = Record::default();
        key.text(env!("CARGO_PKG_VERSION"))?;
        key.text(TexFormat::producer_id())?;
        key.text(env::consts::ARCH)?;
        key.text(env::current_dir().ok()?.to_str()?)?;
        key.text(config.input.to_str()?)?;
        key.text(config.input.canonicalize().ok()?.to_str()?)?;
        key.text(format)?;
        key.number(*size)?;
        key.text(&init.format.checkpoint_identity().ok()?)?;
        key.text(&format!(
            "{:?}/{:?}",
            init.format.input_mode(),
            init.format.code_limits()
        ))?;
        key.environment()?;
        key.number(config.limits.tokens?)?;
        key.number(config.passes.limit.unwrap_or(6))?;
        // Include all option spellings, including namespace selection, grants and paint options.
        key.number(env::args_os().skip(1).len())?;
        for arg in env::args_os().skip(1) {
            key.bytes(arg.as_encoded_bytes())?;
        }
        key.number(config.roots.len())?;
        for path in &config.roots {
            key.text(path.to_str()?)?;
        }
        key.number(config.trees.len())?;
        for tree in &config.trees {
            key.text(tree.root().to_str()?)?;
            key.disk(&tree.root().join("ls-R"))?;
        }
        let checkpoint_store =
            Store::open(root.clone(), &source.path, digest(&key.0), Kind::Preamble);
        key.identity(&config.input.metadata().ok()?)?;
        key.content(source.text.as_bytes())?;
        key.disk(&config.input.with_extension("bbl"))?;
        let store = Store::open(root, &source.path, digest(&key.0), Kind::History)?;
        Some(Self {
            store,
            checkpoint_store,
            restored: false,
            history: Record::default(),
            prefix: None,
            timestamp: digest(format!("{clock:?}").as_bytes()),
            dependency: None,
        })
    }

    pub fn key(&self) -> [u8; 32] {
        self.store.key
    }

    /// Record passes that ran on other threads.
    pub fn settle(cache: &mut Option<Self>, history: Vec<Settled>) {
        for (observations, map, timestamp) in history {
            if let Some(entry) = cache
                && entry.intermediate(&observations, &map, timestamp).is_none()
            {
                *cache = None;
            }
        }
    }

    pub fn trace(cache: Option<&Self>, resume: bool) -> Trace {
        Trace(RefCell::new(cache.and_then(|cache| {
            if resume {
                cache.prefix.clone()
            } else {
                Some(Observations::default())
            }
        })))
    }

    pub fn checkpoint(&mut self, trace: &Trace) {
        self.restored = false;
        self.prefix = trace.0.borrow().clone();
    }

    pub fn intermediate(
        &mut self,
        observations: &[u8],
        map: &SourceMap,
        timestamp: Timestamp,
    ) -> Option<()> {
        self.dependency = Some(
            self.dependency
                .map_or(timestamp, |old| old.combine(timestamp)),
        );
        self.history.bytes(observations)?;
        write_files(&mut self.history, &map.generated_files)?;
        write_protections(&mut self.history, map)
    }

    pub fn save(
        mut self,
        count: usize,
        trace: Trace,
        passes: &Passes<'_>,
        map: &SourceMap,
        timestamp: Timestamp,
    ) -> Option<()> {
        if count < 2 || map.generated_files.is_empty() {
            return None;
        }
        self.history.bytes(passes.bibliography_inputs()?)?;
        self.history.bytes(&trace.0.into_inner()?.data.0)?;
        let mut final_set = Record::default();
        write_files(&mut final_set, &map.generated_files)?;
        self.history.content(&final_set.0)?;
        let dependency = self.dependency?.combine(timestamp);
        for register in dependency.registers {
            self.history.raw(&register.unwrap_or(-1).to_le_bytes())?;
        }
        self.history.raw(match &dependency.date {
            CreationDate::Startup(date) => date,
            _ => &[0; 32],
        })?;
        self.history
            .raw(if dependency.date == CreationDate::Unread {
                &[0; 32]
            } else {
                &self.timestamp
            })?;
        self.history.number(count)?;
        self.store.save(&self.history.0)
    }

    pub fn try_hit<'a>(
        &self,
        config: &'a Config,
        source: &InputSnapshot,
        init: &Initialized,
        clock: JobClock,
        base: &LocalFiles,
        started: Option<Instant>,
    ) -> Option<Hit<'a>> {
        let bytes = self.store.read()?;
        let (data, count) = bytes.split_last_chunk::<4>()?;
        let number = u32::from_le_bytes(*count) as usize;
        if !(2..=config.passes.limit.unwrap_or(6)).contains(&number) {
            return None;
        }
        let (data, timestamp) = data.split_last_chunk::<32>()?;
        let (data, startup) = data.split_last_chunk::<32>()?;
        let (data, registers) = data.split_last_chunk::<32>()?;
        let current = [clock.year(), clock.month(), clock.day(), clock.time()];
        let required: [i64; 4] =
            std::array::from_fn(|i| i64::from_le_bytes(registers.as_chunks::<8>().0[i]));
        if required
            .into_iter()
            .zip(current)
            .any(|(initial, value)| initial != -1 && initial != value)
        {
            return None;
        }
        let changed = *timestamp != [0; 32] && *timestamp != self.timestamp;
        if changed && *startup == [0; 32] {
            return None;
        }
        let mut reader = Reader(data);
        let mut passes = Passes::new(config, base).ok()??;
        passes.observe_bibliography(true);
        let mut provider = base.clone();
        let mut previous = Vec::new();
        for n in 1..number {
            let destinations = replay(&mut provider, &source.path, reader.bytes()?)?;
            let generated = read_files(&mut reader, config, &mut provider)?;
            if passes.stable(n, &generated).ok()?
                || passes.effective(&generated).len() != generated.len()
                || generated.iter().any(|file| {
                    !destinations.contains(&file.path)
                        && !previous.iter().any(|old: &GeneratedFile| {
                            old.path == file.path
                                && old.text == file.text
                                && old.origin == file.origin
                        })
                })
            {
                return None;
            }
            let mut map = read_protections(&mut reader)?;
            previous = generated.clone();
            map.generated_files = generated;
            provider = passes.advance(base, &mut map, &config.output, None).ok()?;
        }
        if reader.bytes()? != passes.bibliography_inputs()? {
            return None;
        }
        let expected = reader.bytes()?;
        let mut fresh = provider.clone();
        replay(&mut provider, &source.path, expected)?;
        let final_set = reader.raw(36)?;
        if !reader.0.is_empty() {
            return None;
        }
        if let Some(started) = started {
            eprintln!(
                "Build cache validated in {:.2} ms",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        let execution_started = started.map(|_| Instant::now());
        let restored =
            self.read_checkpoint(config, source, init, clock, &mut fresh, started.is_some());
        if changed && restored.is_none() {
            return None;
        }
        let trace = if let Some((_, _, observations)) = &restored {
            provider = fresh;
            Trace(RefCell::new(Some(observations.clone())))
        } else {
            Self::trace(Some(self), false)
        };
        let mut observed = trace.provider(&mut provider);
        let mut engine = if let Some((state, _, _)) = restored {
            state.resume(&mut observed)
        } else {
            let mut engine = init
                .format
                .start_job_with_source(source.clone(), &mut observed)
                .ok()?;
            config.start(&mut engine, Some(clock)).ok()?;
            engine
        };
        let mut job = execute_source(&mut engine).ok()?;
        if job.diagnostics != 0
            || engine.read_automatic_seed()
            || (changed && Timestamp::of(&engine).date != CreationDate::Startup(*startup))
            || (*timestamp == [0; 32] && engine.read_creation_date())
            || ((changed || *timestamp == [0; 32])
                && engine
                    .observed_clock_registers()
                    .into_iter()
                    .zip(required)
                    .any(|(read, saved)| read.is_some_and(|value| saved != value)))
        {
            return None;
        }
        job.map.generated_files = passes.effective(&job.map.generated_files);
        if !passes.stable(number, &job.map.generated_files).ok()? {
            return None;
        }
        let mut actual = Record::default();
        write_files(&mut actual, &job.map.generated_files)?;
        let mut fingerprint = Record::default();
        fingerprint.content(&actual.0)?;
        if fingerprint.0 != final_set {
            return None;
        }
        let render_started = started.map(|_| Instant::now());
        let data = job.prepare_render_data(&engine).ok()?;
        drop(engine);
        let Target::Pdf(options) = &config.target else {
            return None;
        };
        let painted = paint_source(
            &mut job,
            &data,
            options,
            &mut provider,
            |files, map, resource, limit| trace.pdf(files, map, resource, limit),
        )
        .ok()?;
        if trace.0.into_inner()?.data.0 != expected {
            return None;
        }
        let initialization = include_initialization(&mut job.map, Some(init));
        let outputs = passes
            .validate(&job.map, &config.output, initialization)
            .ok()?;
        if let (Some(start), Some(end)) = (execution_started, render_started) {
            eprintln!(
                "Build cache hit, 1 execution in {:.2} ms ({number} logical passes)",
                end.duration_since(start).as_secs_f64() * 1000.
            );
        }
        Some(Hit {
            number,
            provider,
            passes,
            job,
            painted,
            outputs,
            render_started,
            dependency: Timestamp {
                date: if *timestamp == [0; 32] {
                    CreationDate::Unread
                } else if *startup != [0; 32] {
                    CreationDate::Startup(*startup)
                } else {
                    CreationDate::Exact
                },
                registers: required.map(|value| (value != -1).then_some(value)),
            },
        })
    }
}

fn write_files(out: &mut Record, files: &[GeneratedFile]) -> Option<()> {
    if files.is_empty() || files.len() > 256 {
        return None;
    }
    out.number(files.len())?;
    for file in files {
        out.text(&file.path)?;
        out.text(&file.text)?;
        out.number(file.origin.span.start)?;
        out.number(file.origin.span.end)?;
        out.raw(&file.origin.expansion.unwrap_or(u32::MAX).to_le_bytes())?;
        let mut state = Record::default();
        state.disk(Path::new(&file.path))?;
        out.bytes(&state.0)?;
    }
    Some(())
}

fn read_files(
    reader: &mut Reader<'_>,
    config: &Config,
    files: &mut LocalFiles,
) -> Option<Vec<GeneratedFile>> {
    let count = reader.number()?;
    if !(1..=256).contains(&count) {
        return None;
    }
    let mut result = Vec::new();
    for _ in 0..count {
        let path = reader.text()?;
        let text = reader.text()?;
        let span = Span {
            start: reader.number()?,
            end: reader.number()?,
        };
        let expansion = u32::from_le_bytes(reader.raw(4)?.try_into().ok()?);
        let origin = Origin {
            span,
            expansion: (expansion != u32::MAX).then_some(expansion),
        };
        let dest = Path::new(path);
        if !dest.starts_with(config.input.parent()?)
            || dest == config.input
            || files.output_path(config.input.to_str()?, path).ok()? != path
            || result.iter().any(|f: &GeneratedFile| f.path == path)
        {
            return None;
        }
        let mut state = Record::default();
        state.disk(dest)?;
        if reader.bytes()? != state.0 {
            return None;
        }
        result.push(GeneratedFile {
            path: path.to_owned(),
            text: text.to_owned(),
            origin,
        });
    }
    Some(result)
}

// Only paths and input roles survive between passes in BuildInputs.
fn write_protections(out: &mut Record, map: &SourceMap) -> Option<()> {
    out.number(map.main_source)?;
    out.number(map.sources.len())?;
    for (i, file) in map.sources.iter().enumerate() {
        out.text(&file.path)?;
        out.raw(&[if map.generated_sources.contains(&i) {
            2
        } else if map.managed_sources.contains(&i) || map.stream_sources.contains(&i) {
            1
        } else {
            0
        }])?;
    }
    out.number(map.binary_main)?;
    out.number(map.binary_sources.len())?;
    for (i, file) in map.binary_sources.iter().enumerate() {
        out.text(&file.path)?;
        out.raw(&[if map.is_managed_binary_source(i) {
            2
        } else if map.is_binary_query(i) {
            1
        } else {
            0
        }])?;
    }
    Some(())
}

fn read_protections(reader: &mut Reader<'_>) -> Option<SourceMap> {
    let mut map = SourceMap {
        main_source: reader.number()?,
        ..SourceMap::default()
    };
    let count = reader.number()?;
    if map.main_source >= count || count > 16_384 {
        return None;
    }
    for i in 0..count {
        let path = reader.text()?.to_owned();
        match reader.raw(1)?[0] {
            0 => {}
            1 => map.managed_sources.push(i),
            2 => map.generated_sources.push(i),
            _ => return None,
        }
        map.sources.push(SourceFile {
            path,
            text: "".into(),
            span: Span { start: 0, end: 0 },
            included_from: None,
        });
    }
    map.binary_main = reader.number()?;
    let count = reader.number()?;
    if map.binary_main > count || count > 16_384 {
        return None;
    }
    for i in 0..count {
        let path = reader.text()?.to_owned();
        match reader.raw(1)?[0] {
            0 => {}
            1 => map.metadata_sources.push(i),
            2 => {
                map.metadata_sources.push(i);
                map.managed_metadata_sources.push(i);
            }
            _ => return None,
        }
        map.binary_sources.push(BinarySource {
            path,
            byte_len: 0,
            loaded_from: map.main_origin(),
        });
    }
    Some(map)
}
