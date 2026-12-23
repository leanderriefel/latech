//! Run the passes of an edited build side by side.
//!
//! The generated files of the previous build predict what each pass will read.
//! Every pass starts at once on its own engine with the predicted files. The
//! results are then settled in order. A pass counts only after its predecessor
//! really produced the files it was given, so a prediction never needs to be
//! trusted. After the first wrong prediction, the ordinary loop continues from
//! the last settled pass.

use super::{
    Cache, Timestamp, read_protections,
    store::{Reader, Record, Store},
    write_protections,
};
use crate::source::{Config, Passes, Prepared, Target, build, include_initialization, load};
use latech_core::{GeneratedFile, JobClock, Origin, SourceMap, Span};
use latech_host::{LocalFiles, Watched};
use latech_pdf::execute_source;
use std::{
    cell::RefCell,
    error::Error,
    ffi::OsString,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

/// Each pass holds a complete engine, so this bounds memory as well as threads.
const MAX_PASSES: usize = 4;
/// The main thread's usual limit. Ordinary passes run there.
const STACK_BYTES: usize = 8 * 1024 * 1024;

type Outputs = Vec<GeneratedFile>;

/// The files left by every pass but the last.
#[derive(Clone, PartialEq)]
pub(super) struct Forecast(Vec<Vec<(String, String)>>);

impl Forecast {
    fn new(produced: &[Outputs]) -> Self {
        let pair = |file: &GeneratedFile| (file.path.clone(), file.text.clone());
        Self(
            produced
                .iter()
                .map(|files| files.iter().map(pair).collect())
                .collect(),
        )
    }

    fn read(store: &Store) -> Option<Self> {
        let bytes = store.read()?;
        let mut reader = Reader(&bytes);
        let count = reader.number()?;
        if !(1..MAX_PASSES).contains(&count) {
            return None;
        }
        let mut passes = Vec::new();
        for _ in 0..count {
            let mut files = Vec::new();
            for _ in 0..reader.number()? {
                files.push((reader.text()?.to_owned(), reader.text()?.to_owned()));
            }
            passes.push(files);
        }
        reader.0.is_empty().then_some(Self(passes))
    }

    fn write(&self) -> Option<Record> {
        let mut out = Record::default();
        out.number(self.0.len())?;
        for files in &self.0 {
            out.number(files.len())?;
            for (path, text) in files {
                out.text(path)?;
                out.text(text)?;
            }
        }
        Some(out)
    }

    fn matches(&self, pass: usize, files: &[GeneratedFile]) -> bool {
        self.0[pass].len() == files.len()
            && self.0[pass]
                .iter()
                .zip(files)
                .all(|((path, text), file)| *path == file.path && *text == file.text)
    }

    /// Prepare the inputs that pass `number` will read if the forecast holds.
    fn inputs(
        &self,
        number: usize,
        passes: &mut Passes<'_>,
        base: &LocalFiles,
    ) -> Option<LocalFiles> {
        let mut next = base.clone();
        for files in &self.0[..number - 1] {
            let files = files
                .iter()
                .map(|(path, text)| GeneratedFile {
                    path: path.clone(),
                    text: text.clone(),
                    origin: Origin {
                        span: Span { start: 0, end: 0 },
                        expansion: None,
                    },
                })
                .collect();
            next = passes.anticipate(base, files).ok()?;
        }
        Some(next)
    }
}

/// The observations, protected inputs and clock reads of one accepted pass.
pub(in crate::source) type Settled = (Vec<u8>, SourceMap, Timestamp);

/// What the ordinary loop would keep from one intermediate pass.
struct Rehearsal {
    key: [u8; 32],
    files: Outputs,
    protections: Record,
    observations: Vec<u8>,
    timestamp: Timestamp,
    watched: Option<Watched>,
}

/// Remembers the generated files of one command for its next build.
pub(in crate::source) struct Forecasts {
    store: Store,
    previous: Option<Arc<Forecast>>,
}

impl Forecasts {
    pub(super) fn new(store: Store) -> Self {
        Self {
            store,
            previous: None,
        }
    }

    pub fn save(&self, produced: &[Outputs]) -> Option<()> {
        let forecast = if produced.len() < MAX_PASSES {
            Forecast::new(produced)
        } else {
            Forecast(Vec::new())
        };
        if self
            .previous
            .as_deref()
            .map_or(forecast.0.is_empty(), |old| *old == forecast)
        {
            return Some(());
        }
        self.store.save(&forecast.write()?.0)
    }

    /// Start every pass but the last. The caller runs the last one.
    pub fn rehearse(
        &mut self,
        input: &OsString,
        arguments: &[OsString],
        clock: JobClock,
    ) -> Option<Rehearsals> {
        let forecast = Arc::new(Forecast::read(&self.store)?);
        self.previous = Some(Arc::clone(&forecast));
        let count = forecast.0.len();
        if thread::available_parallelism().ok()?.get() <= count {
            return None;
        }
        // An early return drops this, which stops the threads already started.
        let mut rehearsals = Rehearsals {
            forecast,
            workers: RefCell::new(Vec::with_capacity(count)),
            valid: Arc::new(AtomicUsize::new(usize::MAX)),
        };
        for number in 1..=count {
            let input = input.clone();
            let arguments = arguments.to_vec();
            let forecast = Arc::clone(&rehearsals.forecast);
            let valid = Arc::clone(&rehearsals.valid);
            let worker = thread::Builder::new()
                .stack_size(STACK_BYTES)
                .spawn(move || {
                    let pass = rehearse(input, arguments, number, &forecast, clock, &valid);
                    if pass.is_none() {
                        valid.fetch_min(number - 1, Ordering::Relaxed);
                    }
                    pass
                })
                .ok()?;
            rehearsals.workers.get_mut().push(worker);
        }
        Some(rehearsals)
    }
}

pub(in crate::source) struct Rehearsals {
    forecast: Arc<Forecast>,
    workers: RefCell<Vec<JoinHandle<Option<Rehearsal>>>>,
    /// The last pass whose inputs can still be real. Later ones stop early.
    valid: Arc<AtomicUsize>,
}

impl Drop for Rehearsals {
    fn drop(&mut self) {
        self.valid.store(0, Ordering::Relaxed);
    }
}

/// The state after the last intermediate pass that really happened.
pub(in crate::source) struct Outcome {
    pub number: usize,
    pub inputs: Option<LocalFiles>,
    pub history: Vec<Settled>,
    /// Every forecast was right, so the last pass also read real inputs.
    pub complete: bool,
}

impl Rehearsals {
    /// The number of the pass left for the caller.
    pub fn last(&self) -> usize {
        self.forecast.0.len() + 1
    }

    /// Whether the last pass is known to have read wrong inputs.
    pub fn failed(&self) -> bool {
        self.valid.load(Ordering::Relaxed) < self.last()
    }

    /// The expected inputs of the last pass and the bibliography they used.
    pub fn last_inputs(
        &self,
        config: &Config,
        base: &LocalFiles,
    ) -> Option<(LocalFiles, Option<Vec<u8>>)> {
        let mut passes = Passes::new(config, base).ok()??;
        passes.observe_bibliography(true);
        let inputs = self.forecast.inputs(self.last(), &mut passes, base)?;
        let bibliography = passes.bibliography_inputs().map(<[u8]>::to_vec);
        Some((inputs, bibliography))
    }

    /// Accept passes in order for as long as their inputs were real.
    #[allow(clippy::too_many_arguments)]
    pub fn settle(
        &self,
        key: [u8; 32],
        config: &Config,
        base: &LocalFiles,
        initialization: &SourceMap,
        passes: &mut Passes<'_>,
        produced: &mut Vec<Outputs>,
        bibliography: Option<&[u8]>,
    ) -> Result<Outcome, Box<dyn Error>> {
        let mut outcome = Outcome {
            number: 0,
            inputs: None,
            history: Vec::new(),
            complete: false,
        };
        for worker in self.workers.take() {
            let number = outcome.number + 1;
            let Some(pass) = worker.join().ok().flatten() else {
                return Ok(outcome);
            };
            let files = passes.effective(&pass.files);
            // The ordinary loop handles convergence and its errors.
            if pass.key != key || !matches!(passes.stable(number, &files), Ok(false)) {
                return Ok(outcome);
            }
            let Some(mut map) = read_protections(&mut Reader(&pass.protections.0)) else {
                return Ok(outcome);
            };
            latech_host::join_watched(pass.watched);
            if number == 1 {
                crate::report_project_diagnostics(initialization, None);
            }
            map.generated_files.clone_from(&files);
            outcome
                .history
                .push((pass.observations, map.clone(), pass.timestamp));
            outcome.inputs = Some(passes.advance(base, &mut map, &config.output, None)?);
            outcome.number = number;
            let expected = self.forecast.matches(number - 1, &files);
            produced.push(files);
            if !expected {
                return Ok(outcome);
            }
        }
        // A database can change between the two bibliography runs.
        outcome.complete = passes.bibliography_inputs() == bibliography && !self.failed();
        Ok(outcome)
    }
}

/// Run one intermediate pass from the command line, as a new process would.
fn rehearse(
    input: OsString,
    arguments: Vec<OsString>,
    number: usize,
    forecast: &Forecast,
    clock: JobClock,
    valid: &AtomicUsize,
) -> Option<Rehearsal> {
    latech_host::start_watching();
    let target = Target::Pdf(Default::default());
    let (mut config, mut paths) = Config::parse(target, true, input, arguments.into_iter()).ok()?;
    let stock = build::configure(&mut config, &mut paths).ok()?;
    let Prepared {
        mut files,
        source,
        initialized,
    } = load(&mut config, &paths, stock.as_ref()).ok()?;
    let init = initialized.filter(|init| init.diagnostics == 0)?;
    for tree in &config.trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    let source = match source {
        Some(source) => source,
        None => crate::native_format::read_source_snapshot(&config.input, init.format.input_mode())
            .ok()?,
    };
    let mut cache = Cache::open(&config, &source, Some(&init), Some(clock))?;
    let mut passes = Passes::new(&config, &files).ok()??;
    passes.observe_bibliography(true);
    let mut provider = forecast.inputs(number, &mut passes, &files)?;
    let restored = cache.restore(&config, &source, &init, clock, &mut provider, false);
    let trace = Cache::trace(Some(&cache), restored.is_some());
    let cancelled = || valid.load(Ordering::Relaxed) < number;
    let mut observed = trace.provider(&mut provider);
    let mut engine = if let Some((state, _)) = &restored {
        state.resume(&mut observed)
    } else {
        let mut engine = init
            .format
            .start_job_with_source(source.clone(), &mut observed)
            .ok()?;
        config.start(&mut engine, Some(clock)).ok()?;
        engine.watch_startup_date();
        engine
    };
    engine.set_cancellation_check(&cancelled);
    let mut job = execute_source(&mut engine).ok()?;
    if job.diagnostics != 0 || engine.read_automatic_seed() {
        return None;
    }
    let timestamp = Timestamp::of(&engine);
    drop(engine);
    let files = job.map.generated_files.clone();
    if !forecast.matches(number - 1, &passes.effective(&files)) {
        valid.fetch_min(number, Ordering::Relaxed);
    }
    if include_initialization(&mut job.map, Some(&init)).is_some() {
        return None;
    }
    let mut protections = Record::default();
    write_protections(&mut protections, &job.map)?;
    Some(Rehearsal {
        key: cache.key(),
        files,
        protections,
        observations: trace.0.into_inner()?.data.0,
        timestamp,
        watched: latech_host::finish_watching(),
    })
}
