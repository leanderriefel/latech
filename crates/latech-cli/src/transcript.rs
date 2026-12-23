//! Project messages, copied while a build may be stored for reuse.
use std::cell::RefCell;

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Transcript {
    pub stderr: String,
    pub stdout: String,
}

const MAX_BYTES: usize = 1024 * 1024;

thread_local! {
    static COPY: RefCell<Option<Transcript>> = const { RefCell::new(None) };
}

pub(super) fn start() {
    COPY.set(Some(Transcript::default()));
}

/// The messages since `start`, unless they exceeded the copy limit.
pub(super) fn finish() -> Option<Transcript> {
    COPY.take()
}

fn copy(line: &str, stream: fn(&mut Transcript) -> &mut String) {
    COPY.with_borrow_mut(|copy| {
        let Some(transcript) = copy else { return };
        let text = stream(transcript);
        if line.len() > MAX_BYTES.saturating_sub(text.len()) {
            *copy = None;
        } else {
            text.push_str(line);
        }
    });
}

pub(super) fn error_line(message: std::fmt::Arguments<'_>) {
    let line = format!("{message}\n");
    eprint!("{line}");
    copy(&line, |transcript| &mut transcript.stderr);
}

pub(super) fn output_line(message: std::fmt::Arguments<'_>) {
    let line = format!("{message}\n");
    print!("{line}");
    copy(&line, |transcript| &mut transcript.stdout);
}
