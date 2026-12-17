//! Recheck a TeX pass against the next pass's host, including failed lookups.

use super::LocalFiles;
use latech_core::{
    BinaryFileInfo, BinaryInputSource, GeneratedFile, InputProvider, InputSnapshot, InputSource,
    JobClock,
};
use std::{cell::Cell, path::Path, rc::Rc};

const MAX_REQUESTS: usize = 16_384;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// A recording of one pass. A checkpoint can split off the prefix while the
/// engine still borrows its provider. Both parts share one budget.
pub struct InputJournal(Cell<Option<Log>>);

struct Log {
    requests: Vec<Request>,
    split: usize,
    bytes: usize,
}

/// Ordered host observations for a single job with an unchanged main input and format.
pub struct PrefixInputs(Vec<Request>);

/// Observations after the checkpoint, or from the whole pass without one.
pub struct RemainingInputs(Vec<Request>);

pub struct Recording<'a> {
    provider: &'a mut dyn InputProvider,
    journal: &'a InputJournal,
}

struct Request {
    parent: Rc<str>,
    name: Rc<str>,
    probe: Probe,
}

enum Probe {
    Clock(Option<JobClock>),
    OutputPath(String),
    ManagedOutput(bool),
    ManagedOutputPath(Option<String>),
    SameOutputIdentity(bool),
    Load(InputSource),
    TryLoad(Option<InputSource>),
    Source(Option<InputSnapshot>),
    ReadStream(Option<InputSnapshot>),
    LoadBinary(BinaryInputSource),
    TryLoadBinary(Option<BinaryInputSource>),
    FileBytes(Option<BinaryInputSource>),
    FileSize(Option<BinaryFileInfo>),
}

impl Default for InputJournal {
    fn default() -> Self {
        Self(Cell::new(Some(Log {
            requests: Vec::new(),
            split: 0,
            bytes: 0,
        })))
    }
}

impl InputJournal {
    pub fn record<'a>(&'a self, provider: &'a mut dyn InputProvider) -> Recording<'a> {
        Recording {
            provider,
            journal: self,
        }
    }

    /// Split off the observations so far and keep recording.
    /// An error or an exceeded budget discards the journal without changing execution.
    pub fn checkpoint(&self) -> Option<PrefixInputs> {
        let mut log = self.0.take()?;
        let requests = std::mem::take(&mut log.requests);
        log.split += requests.len();
        self.0.set(Some(log));
        Some(PrefixInputs(requests))
    }

    /// Whether every observation so far fits the journal.
    pub fn is_active(&self) -> bool {
        let log = self.0.take();
        let active = log.is_some();
        self.0.set(log);
        active
    }

    /// End a recording whose observations all belong to the prefix.
    pub fn finish(&self) -> Option<PrefixInputs> {
        Some(PrefixInputs(self.0.take()?.requests))
    }

    /// End the recording with the observations since the last checkpoint.
    pub fn remaining(&self) -> Option<RemainingInputs> {
        Some(RemainingInputs(self.0.take()?.requests))
    }

    fn observe(&self, parent: &str, name: &str, probe: impl FnOnce() -> Option<Probe>) {
        let Some(mut log) = self.0.take() else { return };
        if log.split + log.requests.len() == MAX_REQUESTS {
            return;
        }
        let Some(probe) = probe() else { return };
        log.bytes = log
            .bytes
            .saturating_add(parent.len())
            .saturating_add(name.len())
            .saturating_add(probe.bytes());
        if log.bytes > MAX_BYTES {
            return;
        }
        fn share(value: &str, previous: Option<&Rc<str>>) -> Rc<str> {
            match previous {
                Some(old) if old.as_ref() == value => Rc::clone(old),
                _ => Rc::from(value),
            }
        }
        let previous = log.requests.last();
        log.requests.push(Request {
            parent: share(parent, previous.map(|r| &r.parent)),
            name: share(name, previous.map(|r| &r.name)),
            probe,
        });
        self.0.set(Some(log));
    }

    fn result<T: Clone>(
        &self,
        parent: &str,
        name: &str,
        result: Result<T, String>,
        probe: fn(T) -> Probe,
    ) -> Result<T, String> {
        self.observe(parent, name, || result.as_ref().ok().cloned().map(probe));
        result
    }
}

impl PrefixInputs {
    /// Use the same fresh pass provider for validation and subsequent execution.
    /// A failed replay must leave its input caches and read budgets untouched.
    pub fn matches(&self, provider: &mut LocalFiles) -> bool {
        if !provider.cache.is_empty() || !provider.binary_cache.is_empty() {
            return false;
        }
        commit(&self.0, provider)
    }
}

impl RemainingInputs {
    /// Reject a pass whose own outputs visibly replace what it read, such as a
    /// missing or stale AUX, without touching the host. Acceptance is only a
    /// hint. `matches` still decides.
    pub fn may_match(&self, outputs: &[GeneratedFile]) -> bool {
        !self.0.iter().any(|request| {
            let (path, bytes) = match &request.probe {
                Probe::TryLoad(old) => (
                    old.as_ref().map(|s| s.path.as_str()),
                    old.as_ref().map(|s| s.text.as_bytes()),
                ),
                Probe::Source(old) | Probe::ReadStream(old) => (
                    old.as_ref().map(|s| s.path.as_str()),
                    old.as_ref().map(|s| s.text.as_bytes()),
                ),
                _ => return false,
            };
            outputs.iter().any(|file| match path {
                Some(path) => file.path == path && Some(file.text.as_bytes()) != bytes,
                None => Path::new(&file.path).file_name() == Path::new(&*request.name).file_name(),
            })
        })
    }

    /// Continue on a provider that already matched the prefix. Success leaves
    /// it as a repeated execution would. Failure leaves it at the prefix.
    pub fn matches(&self, provider: &mut LocalFiles) -> bool {
        commit(&self.0, provider)
    }
}

fn commit(requests: &[Request], provider: &mut LocalFiles) -> bool {
    let mut next = provider.clone();
    let matched = replay(requests, &mut next);
    if matched {
        *provider = next;
    }
    matched
}

fn replay(requests: &[Request], files: &mut dyn InputProvider) -> bool {
    requests
        .iter()
        .all(|request| request.probe.matches(files, &request.parent, &request.name))
}

impl Probe {
    fn bytes(&self) -> usize {
        match self {
            Self::Clock(_) | Self::ManagedOutput(_) | Self::SameOutputIdentity(_) => 0,
            Self::OutputPath(path) | Self::ManagedOutputPath(Some(path)) => path.len(),
            Self::Load(s) | Self::TryLoad(Some(s)) => s.path.len() + s.text.len(),
            Self::Source(Some(s)) | Self::ReadStream(Some(s)) => {
                s.path.len() + s.text.storage_bytes()
            }
            Self::LoadBinary(s) | Self::TryLoadBinary(Some(s)) | Self::FileBytes(Some(s)) => {
                s.path.len() + s.data.len()
            }
            Self::FileSize(Some(s)) => s.path.len(),
            Self::ManagedOutputPath(None)
            | Self::TryLoad(None)
            | Self::Source(None)
            | Self::ReadStream(None)
            | Self::TryLoadBinary(None)
            | Self::FileBytes(None)
            | Self::FileSize(None) => 0,
        }
    }

    fn matches(&self, files: &mut dyn InputProvider, parent: &str, name: &str) -> bool {
        fn text(s: &InputSource) -> (&str, &str) {
            (&s.path, &s.text)
        }
        fn source(s: &InputSnapshot) -> (&str, &[u8]) {
            (&s.path, s.text.as_bytes())
        }
        fn binary(s: &BinaryInputSource) -> (&str, &[u8]) {
            (&s.path, &s.data)
        }
        fn size(s: &BinaryFileInfo) -> (&str, usize) {
            (&s.path, s.byte_len)
        }

        match self {
            Self::Clock(clock) => files.job_clock() == *clock,
            Self::OutputPath(path) => files.output_path(parent, name).as_ref() == Ok(path),
            Self::ManagedOutput(allowed) => files.managed_output(name) == Ok(*allowed),
            Self::ManagedOutputPath(path) => {
                files.managed_output_path(parent, name).as_ref() == Ok(path)
            }
            Self::SameOutputIdentity(same) => files.same_output_identity(parent, name) == *same,
            Self::Load(old) => files
                .load(parent, name)
                .is_ok_and(|new| text(&new) == text(old)),
            Self::TryLoad(old) => files
                .try_load(parent, name)
                .is_ok_and(|new| new.as_ref().map(text) == old.as_ref().map(text)),
            Self::Source(old) => files
                .try_load_source(parent, name)
                .is_ok_and(|new| new.as_ref().map(source) == old.as_ref().map(source)),
            Self::ReadStream(old) => files
                .try_load_read_stream(parent, name)
                .is_ok_and(|new| new.as_ref().map(source) == old.as_ref().map(source)),
            Self::LoadBinary(old) => files
                .load_binary(parent, name)
                .is_ok_and(|new| binary(&new) == binary(old)),
            Self::TryLoadBinary(old) => files
                .try_load_binary(parent, name)
                .is_ok_and(|new| new.as_ref().map(binary) == old.as_ref().map(binary)),
            Self::FileBytes(old) => files
                .try_load_file_bytes(parent, name)
                .is_ok_and(|new| new.as_ref().map(binary) == old.as_ref().map(binary)),
            Self::FileSize(old) => files
                .file_size(parent, name)
                .is_ok_and(|new| new.as_ref().map(size) == old.as_ref().map(size)),
        }
    }
}

macro_rules! record_lookup {
    ($method:ident, $probe:ident, $value:ty) => {
        fn $method(&mut self, parent: &str, name: &str) -> Result<$value, String> {
            let result = self.provider.$method(parent, name);
            self.journal.result(parent, name, result, Probe::$probe)
        }
    };
}

impl InputProvider for Recording<'_> {
    fn job_clock(&self) -> Option<JobClock> {
        let clock = self.provider.job_clock();
        self.journal.observe("", "", || Some(Probe::Clock(clock)));
        clock
    }

    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        self.journal.result(
            "",
            path,
            self.provider.managed_output(path),
            Probe::ManagedOutput,
        )
    }

    fn same_output_identity(&self, left: &str, right: &str) -> bool {
        let same = self.provider.same_output_identity(left, right);
        self.journal
            .observe(left, right, || Some(Probe::SameOutputIdentity(same)));
        same
    }

    record_lookup!(output_path, OutputPath, String);
    record_lookup!(managed_output_path, ManagedOutputPath, Option<String>);
    record_lookup!(load, Load, InputSource);
    record_lookup!(try_load, TryLoad, Option<InputSource>);
    record_lookup!(try_load_source, Source, Option<InputSnapshot>);
    record_lookup!(try_load_read_stream, ReadStream, Option<InputSnapshot>);
    record_lookup!(load_binary, LoadBinary, BinaryInputSource);
    record_lookup!(try_load_binary, TryLoadBinary, Option<BinaryInputSource>);
    record_lookup!(try_load_file_bytes, FileBytes, Option<BinaryInputSource>);
    record_lookup!(file_size, FileSize, Option<BinaryFileInfo>);
}

#[test]
fn replay_stops_at_the_first_error_even_on_a_repeated_lookup() {
    struct Files {
        seen: Vec<String>,
        fail_at: usize,
    }

    impl InputProvider for Files {
        fn load(&mut self, _: &str, name: &str) -> Result<InputSource, String> {
            self.seen.push(name.to_owned());
            if self.seen.len() == self.fail_at {
                return Err("read failed".into());
            }
            Ok(InputSource {
                path: name.to_owned(),
                text: "contents".into(),
            })
        }
    }

    let journal = InputJournal::default();
    let mut files = Files {
        seen: Vec::new(),
        fail_at: 0,
    };
    let mut recording = journal.record(&mut files);
    for name in ["a", "b", "a", "c"] {
        recording.load("main", name).unwrap();
    }
    let inputs = journal.finish().unwrap();
    let mut next = Files {
        seen: Vec::new(),
        fail_at: 3,
    };
    assert!(!replay(&inputs.0, &mut next));
    assert_eq!(next.seen, ["a", "b", "a"]);
}

#[test]
fn a_checkpoint_keeps_one_request_budget_and_survives_a_later_overflow() {
    struct Files;
    impl InputProvider for Files {
        fn load(&mut self, _: &str, name: &str) -> Result<InputSource, String> {
            Err(name.to_owned())
        }
    }

    for (after, complete) in [(MAX_REQUESTS - 1, true), (MAX_REQUESTS, false)] {
        let journal = InputJournal::default();
        let mut files = Files;
        let recording = journal.record(&mut files);
        recording.same_output_identity("a", "a");
        let prefix = journal.checkpoint().unwrap();
        for _ in 0..after {
            recording.same_output_identity("a", "b");
        }
        assert_eq!(prefix.0.len(), 1);
        assert_eq!(
            journal.remaining().map(|rest| rest.0.len()),
            complete.then_some(after)
        );
    }

    let journal = InputJournal::default();
    let mut files = Files;
    let mut recording = journal.record(&mut files);
    assert!(journal.checkpoint().is_some());
    recording.load("main", "missing").unwrap_err();
    assert!(journal.remaining().is_none());
}

#[test]
fn remaining_inputs_continue_from_the_prefix_or_leave_it_unchanged() {
    use std::fs;

    let root = std::env::temp_dir().join(format!("latech-journal-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let main = root.join("main.tex");
    let main = main.to_str().unwrap();
    for name in ["prefix.tex", "body.tex", "main.aux"] {
        fs::write(root.join(name), "same").unwrap();
    }
    let record = |names: [&str; 2]| {
        let journal = InputJournal::default();
        let mut files = LocalFiles::new(&root);
        let mut recording = journal.record(&mut files);
        recording.try_load_source(main, "prefix.tex").unwrap();
        let prefix = journal.checkpoint().unwrap();
        for name in names {
            recording.try_load_source(main, name).unwrap();
        }
        (prefix, journal.remaining().unwrap())
    };
    let output = |text: &str| GeneratedFile {
        path: root.join("main.aux").to_str().unwrap().to_owned(),
        text: text.to_owned(),
        origin: latech_core::SourceMap::default().main_origin(),
    };
    let next = |text: &str| LocalFiles::new(&root).for_pass(&[output(text)]).unwrap();

    let (prefix, rest) = record(["main.aux", "body.tex"]);
    assert!(rest.may_match(&[output("same")]) && !rest.may_match(&[output("new")]));
    let mut files = next("same");
    assert!(prefix.matches(&mut files) && rest.matches(&mut files));
    assert_eq!(files.cache.len(), 2);

    let mut files = next("new");
    assert!(prefix.matches(&mut files) && !rest.matches(&mut files));
    assert_eq!(files.cache.len(), 1);

    fs::write(root.join("body.tex"), "later").unwrap();
    let mut files = next("same");
    assert!(prefix.matches(&mut files) && !rest.matches(&mut files));
    assert_eq!(files.cache.len(), 1);

    fs::remove_file(root.join("main.aux")).unwrap();
    let (_, rest) = record(["main.aux", "body.tex"]);
    assert!(!rest.may_match(&[output("same")]));
    assert!(!rest.matches(&mut next("same")));
    fs::remove_dir_all(root).unwrap();
}
