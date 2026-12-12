//! Latest-per-URI automatic analysis. Pending snapshots retain a bounded set of
//! unique source buffers; superseded work is removed before another is admitted.
use super::*;
use std::{collections::HashSet, sync::Condvar};

const MAX_PENDING: usize = MAX_OPEN_DOCUMENTS;
const MAX_PENDING_BYTES: usize = MAX_OPEN_BYTES;

struct Queued {
    deadline: Instant,
    job: CompileJob,
    texts: Vec<(usize, usize)>,
}

#[derive(Default)]
struct State {
    pending: HashMap<String, Queued>,
    // Address identity is only an accounting key. The queued CompileJob owns
    // every Arc throughout its reservation; pointers are never dereferenced.
    texts: HashMap<usize, (usize, usize)>,
    bytes: usize,
    closed: bool,
    sources: source_profile::Settings,
    reset_source: bool,
}

enum Work {
    ClearSource,
    Compile(CompileJob),
}

impl State {
    fn remove(&mut self, uri: &str) -> Option<CompileJob> {
        let queued = self.pending.remove(uri)?;
        for (key, bytes) in queued.texts {
            let (references, _) = self.texts.get_mut(&key).expect("pending text reservation");
            *references -= 1;
            if *references == 0 {
                self.texts.remove(&key);
                self.bytes -= bytes;
            }
        }
        Some(queued.job)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Clone, Default)]
pub(super) struct CompileQueue(Arc<Shared>);

impl CompileQueue {
    pub(super) fn source_profile(&self, uri: &str) -> Option<Arc<source_profile::Profile>> {
        self.0
            .state
            .lock()
            .expect("compiler queue lock")
            .sources
            .profile(uri)
    }

    pub(super) fn source_revision(&self) -> Option<u64> {
        self.0
            .state
            .lock()
            .expect("compiler queue lock")
            .sources
            .current()
            .map(|profile| profile.revision)
    }

    pub(super) fn with_current_source<T>(
        &self,
        profile: &Arc<source_profile::Profile>,
        operation: impl FnOnce() -> T,
    ) -> Option<T> {
        let state = self.0.state.lock().expect("compiler queue lock");
        state.sources.is_current(profile).then(operation)
    }

    pub(super) fn configure_source(&self, params: &Value) -> Result<bool, String> {
        let changed = {
            let mut state = self.0.state.lock().expect("compiler queue lock");
            let changed = state.sources.configure(params)?;
            state.reset_source |= changed;
            changed
        };
        if changed {
            self.0.changed.notify_one();
        }
        Ok(changed)
    }

    pub(super) fn source_context_changed(&self, params: &Value) -> Result<(), String> {
        let profile = self
            .0
            .state
            .lock()
            .expect("compiler queue lock")
            .sources
            .current();
        // Filesystem alias checks happen outside the application lock.
        if let Some(profile) = profile
            && profile.context_changed(params)
        {
            let mut state = self.0.state.lock().expect("compiler queue lock");
            state.reset_source |= state.sources.reload(&profile)?;
            drop(state);
            self.0.changed.notify_one();
        }
        Ok(())
    }

    pub(super) fn remove(&self, uri: &str) {
        self.0
            .state
            .lock()
            .expect("compiler queue lock")
            .remove(uri);
        self.0.changed.notify_one();
    }

    pub(super) fn submit(&self, job: CompileJob) -> Result<(), (Box<CompileJob>, &'static str)> {
        let uri = job.uri.as_str().to_owned();
        let mut seen = HashSet::new();
        let texts: Vec<_> = std::iter::once(&job.text)
            .chain(job.overlays.iter().map(|(_, text)| text))
            .filter_map(|text| {
                let key = Arc::as_ptr(text).cast::<u8>() as usize;
                seen.insert(key).then_some((key, text.len()))
            })
            .collect();
        let mut state = self.0.state.lock().expect("compiler queue lock");
        state.remove(&uri);
        if state.closed {
            return Err((Box::new(job), "automatic compiler worker stopped"));
        }
        let additional: usize = texts
            .iter()
            .filter(|(key, _)| !state.texts.contains_key(key))
            .map(|(_, bytes)| bytes)
            .sum();
        if state.pending.len() >= MAX_PENDING
            || additional > MAX_PENDING_BYTES.saturating_sub(state.bytes)
        {
            return Err((
                Box::new(job),
                "automatic compiler snapshot queue exceeds 64 MiB; analysis deferred until another edit or explicit compilation",
            ));
        }
        for &(key, bytes) in &texts {
            let entry = state.texts.entry(key).or_insert((0, bytes));
            entry.0 += 1;
        }
        state.bytes += additional;
        state.pending.insert(
            uri,
            Queued {
                deadline: Instant::now() + Duration::from_millis(150),
                job,
                texts,
            },
        );
        self.0.changed.notify_one();
        Ok(())
    }

    fn next(&self) -> Option<Work> {
        let mut state = self.0.state.lock().expect("compiler queue lock");
        loop {
            if state.closed {
                return None;
            }
            if std::mem::take(&mut state.reset_source) {
                return Some(Work::ClearSource);
            }
            let next = state
                .pending
                .iter()
                .min_by_key(|(_, queued)| queued.deadline)
                .map(|(uri, queued)| (uri.clone(), queued.deadline));
            if let Some((uri, deadline)) = next {
                let wait = deadline.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    return state.remove(&uri).map(Work::Compile);
                }
                state = self
                    .0
                    .changed
                    .wait_timeout(state, wait)
                    .expect("compiler queue lock")
                    .0;
            } else {
                state = self.0.changed.wait(state).expect("compiler queue lock");
            }
        }
    }

    pub(super) fn close(&self) {
        let mut state = self.0.state.lock().expect("compiler queue lock");
        state.closed = true;
        state.pending.clear();
        state.texts.clear();
        state.bytes = 0;
        self.0.changed.notify_all();
    }
}

pub(super) fn run(
    queue: CompileQueue,
    versions: VersionMap,
    output: Output,
    font: Arc<Font<'static>>,
) {
    let mut sources = source_profile::Cache::default();
    while let Some(work) = queue.next() {
        let job = match work {
            Work::ClearSource => {
                sources.clear();
                continue;
            }
            Work::Compile(job) => job,
        };
        let stale = || {
            versions
                .lock()
                .expect("version state lock")
                .latest
                .get(job.uri.as_str())
                != Some(&job.generation)
        };
        if stale() {
            continue;
        }
        let (diagnostics, source_report) = if let Some(profile) = &job.source_profile {
            let Some(mut report) = sources.diagnose(&job, profile, &stale) else {
                continue;
            };
            (std::mem::take(&mut report.diagnostics), Some(report))
        } else {
            (compiler_diagnostics(&job, &font, &stale), None)
        };
        if !stale() {
            publish_result(job, diagnostics, source_report, &versions, &output);
        }
    }
}

/// A selected source root still completes when snapshot admission fails. Its
/// captured text/overlays are released without entering the compiler worker.
pub(super) fn rejected(job: CompileJob, error: &str, versions: &VersionMap, output: &Output) {
    eprintln!("latech-lsp: {error}");
    let Some(profile) = &job.source_profile else {
        return;
    };
    let mut report = source_profile::Report::configuration(
        profile,
        &format!("Source execution was not admitted: {error}"),
    );
    let diagnostics = std::mem::take(&mut report.diagnostics);
    publish_result(job, diagnostics, Some(report), versions, output);
}

fn publish_result(
    mut job: CompileJob,
    diagnostics: Vec<Diagnostic>,
    source_report: Option<source_profile::Report>,
    versions: &VersionMap,
    output: &Output,
) {
    if diagnostics.is_empty() && source_report.is_none() {
        return;
    }
    let diagnostic_count = diagnostics.len();
    let key = job.uri.as_str();
    job.raw.extend(diagnostics);
    let message = Message::Notification(Notification::new(
        "textDocument/publishDiagnostics".into(),
        PublishDiagnosticsParams::new(job.uri.clone(), job.raw, Some(job.version)).to_json(),
    ));
    let published = match output.publish_current(message, versions, key, job.generation) {
        Ok(false) => return,
        Ok(true) => true,
        Err(error) => {
            eprintln!("latech-lsp: automatic diagnostic publication failed: {error}");
            false
        }
    };
    if let Some(report) = source_report {
        {
            let mut state = versions.lock().expect("version state lock");
            if state.latest.get(key) != Some(&job.generation) {
                return;
            }
            state.source_definitions = report.definitions.map(Arc::new);
        }
        // Writer FIFO places this fence after the full diagnostics frame.
        // The same generation guard suppresses obsolete completions too.
        let complete = Message::Notification(Notification::new(
            "latech/sourceDiagnosticsComplete".into(),
            json!({"uri": key, "version": job.version, "generation": job.generation,
                "profileRevision": report.revision, "formatIdentity": report.identity,
                "inputMode": report.input_mode, "succeeded": report.succeeded,
                "diagnosticsPublished": published, "compilerDiagnosticCount": diagnostic_count,
                "pages": report.pages, "omittedDiagnostics": report.omitted,
                "logMessageCount": report.log_message_count}),
        ));
        if let Err(error) = output.publish_current(complete, versions, key, job.generation) {
            eprintln!("latech-lsp: source diagnostic completion failed: {error}");
        }
    }
}
