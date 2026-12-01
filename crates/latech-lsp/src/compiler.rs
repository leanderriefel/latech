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
    pub(super) fn remove(&self, uri: &str) {
        self.0
            .state
            .lock()
            .expect("compiler queue lock")
            .remove(uri);
        self.0.changed.notify_one();
    }

    pub(super) fn submit(&self, job: CompileJob) -> Result<(), &'static str> {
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
            return Err("automatic compiler worker stopped");
        }
        let additional: usize = texts
            .iter()
            .filter(|(key, _)| !state.texts.contains_key(key))
            .map(|(_, bytes)| bytes)
            .sum();
        if state.pending.len() >= MAX_PENDING
            || additional > MAX_PENDING_BYTES.saturating_sub(state.bytes)
        {
            return Err(
                "automatic compiler snapshot queue exceeds 64 MiB; analysis deferred until another edit or explicit compilation",
            );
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

    fn next(&self) -> Option<CompileJob> {
        let mut state = self.0.state.lock().expect("compiler queue lock");
        loop {
            if state.closed {
                return None;
            }
            let next = state
                .pending
                .iter()
                .min_by_key(|(_, queued)| queued.deadline)
                .map(|(uri, queued)| (uri.clone(), queued.deadline));
            if let Some((uri, deadline)) = next {
                let wait = deadline.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    return state.remove(&uri);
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
    while let Some(mut job) = queue.next() {
        let key = job.uri.as_str().to_owned();
        if versions
            .lock()
            .expect("version state lock")
            .latest
            .get(&key)
            != Some(&job.generation)
        {
            continue;
        }
        let diagnostics = compiler_diagnostics(&job, &font);
        if diagnostics.is_empty() {
            continue;
        }
        job.raw.extend(diagnostics);
        let message = Message::Notification(Notification::new(
            "textDocument/publishDiagnostics".into(),
            PublishDiagnosticsParams::new(job.uri, job.raw, Some(job.version)).to_json(),
        ));
        if let Err(error) = output.publish_current(message, &versions, &key, job.generation) {
            eprintln!("latech-lsp: automatic diagnostic publication failed: {error}");
        }
    }
}
