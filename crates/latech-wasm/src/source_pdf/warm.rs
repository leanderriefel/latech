//! Continue a job from a point that an earlier job already reached.
//!
//! Most edits change one paragraph, and everything before it runs as it did
//! last time. A retained format therefore keeps the engine state at the end of
//! the last preamble, before recent edits and at a few other places. A later
//! job continues at the furthest point where it starts with the same bytes and
//! its project gives the same answers to every request made so far. Reruns
//! within one job do the same.

use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use latech_core::{
    InputJournal, InputProvider, InputSnapshot, JobClock, PrefixInputs, SourceText, TexEngine,
    TexFormat, TexPreamble,
};

#[cfg(test)]
thread_local! {
    /// Main input offsets where jobs continued.
    pub(crate) static RESUMED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

const MAX_PREAMBLES: usize = 4;
/// Each pass of a rerun reads other auxiliary files and needs its own points.
const MAX_BODIES: usize = 24;
/// Points that divide a document, for edits in a new place.
const PARTS: usize = 8;
const MIN_PART_BYTES: usize = 4 * 1024;

/// Options that change execution without changing an input.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct JobKey {
    pub max_tokens: usize,
    /// Jobs that recover from errors always start from the format.
    pub recovers: bool,
}

struct Point {
    clock: Option<JobClock>,
    state: TexPreamble,
    /// Every request before this point. Later points share the first parts.
    inputs: Vec<Rc<PrefixInputs>>,
    in_document: bool,
}

impl Point {
    fn refresh_clock(
        &mut self,
        clock: Option<JobClock>,
        format: &TexFormat,
        source: &InputSnapshot,
    ) -> bool {
        if self.clock == clock {
            return true;
        }
        let Some((old, current)) = self.clock.zip(clock) else {
            return false;
        };
        let Some(new) = self.state.with_job_clock(format, source, old, current) else {
            return false;
        };
        self.state = new;
        self.clock = clock;
        true
    }
}

pub(super) struct Captured {
    key: JobKey,
    source: SourceText,
    /// The end of the preamble, or zero if there is none.
    document: usize,
    /// The first byte that the last change to the main input touched.
    edit: Option<usize>,
    /// Address space for the main input. Every pass uses the same addresses.
    capacity: usize,
    /// From the least to the most recently used.
    points: Vec<Point>,
}

pub(super) struct Preamble<'a> {
    /// Outlives this job. It is empty while the job runs.
    retained: Option<&'a RefCell<Option<Captured>>>,
    captured: Captured,
    /// Whether this job captures points.
    enabled: bool,
}

impl<'a> Preamble<'a> {
    pub fn new(
        retained: Option<&'a RefCell<Option<Captured>>>,
        key: JobKey,
        source: &InputSnapshot,
        reruns: bool,
    ) -> Self {
        // This only schedules the capture. TeX still decides what the text
        // means, including in a comment or a macro.
        const BEGIN: &[u8] = br"\begin{document}";
        const ROOM: usize = 64 * 1024;
        let bytes = source.text.as_bytes();
        let enabled = !key.recovers && (retained.is_some() || reruns);
        let document = enabled
            .then(|| bytes.windows(BEGIN.len()).position(|text| text == BEGIN))
            .flatten()
            .unwrap_or(0);
        let mut captured = retained
            .and_then(RefCell::take)
            .filter(|old| enabled && old.key == key && bytes.len() <= old.capacity)
            .unwrap_or_else(|| Captured {
                key,
                source: source.text.clone(),
                document,
                edit: None,
                capacity: bytes.len() + bytes.len() / 2 + ROOM,
                points: Vec::new(),
            });
        captured.points.retain(|point| point.state.accepts(source));
        let old = captured.source.as_bytes();
        captured.document = document;
        if enabled && old != bytes {
            captured.edit = Some(common_prefix(old, bytes));
            captured.source = source.text.clone();
        }
        Self {
            retained,
            captured,
            enabled,
        }
    }

    /// Continue at the furthest matching point, if there is one. Record the
    /// requests of this pass if it can capture another point.
    pub fn start<'e>(
        &'e mut self,
        source: &InputSnapshot,
        provider: &mut dyn InputProvider,
        format: &TexFormat,
    ) -> Start<'e> {
        let clock = provider.job_clock();
        let points = &mut self.captured.points;
        let mut order: Vec<_> = (0..points.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(points[index].state.main_offset()));
        // Points share the requests of the preamble. Ask those only once.
        let mut asked: Vec<(*const PrefixInputs, bool)> = Vec::new();
        let found = order.into_iter().find(|&index| {
            let point = &mut points[index];
            point.inputs.iter().all(|inputs| {
                let id = Rc::as_ptr(inputs);
                if let Some((_, matches)) = asked.iter().find(|(old, _)| *old == id) {
                    return *matches;
                }
                let matches = inputs.replay_files(provider);
                asked.push((id, matches));
                matches
            }) && point.refresh_clock(clock, format, source)
        });
        if let Some(index) = found {
            points[index..].rotate_left(1);
        }
        let reached = found.map(|_| points.last().expect("matching point").state.main_offset());
        let mut offsets = Vec::new();
        if self.enabled {
            let Captured { document, edit, .. } = self.captured;
            offsets = capture_offsets(source.text.as_bytes(), document, edit);
            offsets.retain(|offset| Some(*offset) > reached);
        }
        Start {
            clock,
            resumes: found.is_some(),
            offsets: offsets.into(),
            captured: &mut self.captured,
        }
    }
}

impl Drop for Preamble<'_> {
    /// Keep the points when the document has an error.
    fn drop(&mut self) {
        if let Some(retained) = self.retained
            && !self.captured.points.is_empty()
        {
            let empty = Captured {
                points: Vec::new(),
                source: SourceText::utf8(""),
                ..self.captured
            };
            retained.replace(Some(std::mem::replace(&mut self.captured, empty)));
        }
    }
}

/// How one pass begins, and what it captures.
pub(super) struct Start<'e> {
    clock: Option<JobClock>,
    captured: &'e mut Captured,
    resumes: bool,
    /// Where to capture, in ascending order.
    offsets: VecDeque<usize>,
}

impl<'e> Start<'e> {
    pub fn captures(&self) -> bool {
        !self.offsets.is_empty()
    }

    pub fn resume<'p>(
        &self,
        source: &InputSnapshot,
        provider: &'p mut dyn InputProvider,
    ) -> Result<TexEngine<'p>, &'p mut dyn InputProvider> {
        if !self.resumes {
            return Err(provider);
        }
        let state = &self.captured.points.last().expect("matching point").state;
        #[cfg(test)]
        RESUMED.with_borrow_mut(|all| all.push(state.main_offset()));
        Ok(state.resume_with_source(source, provider))
    }

    /// Record the state of the engine when it reaches the offsets. Call this for
    /// each pass, since later passes rely on the reserved addresses.
    pub fn capture(self, engine: &mut TexEngine<'e>, journal: &'e InputJournal, len: usize) {
        let Self {
            clock,
            captured,
            resumes,
            mut offsets,
        } = self;
        let mut inputs = Vec::new();
        if resumes {
            inputs.clone_from(&captured.points.last().expect("matching point").inputs);
        } else {
            engine.reserve_main_input(captured.capacity - len);
        }
        let Some(&first) = offsets.front() else {
            return;
        };
        let edit = captured.edit.unwrap_or(usize::MAX);
        let document = captured.document;
        let points = &mut captured.points;
        engine.capture_points_from(first, move |point| {
            let reached = point.main_offset();
            // Without a complete record, a later job could not check its inputs.
            if !journal.is_active() {
                return None;
            }
            // The next edit is likely here too. A point after it cannot help.
            while offsets
                .front()
                .is_some_and(|at| *at <= edit && reached > edit)
            {
                offsets.pop_front();
            }
            let next = *offsets.front()?;
            if next > reached {
                return Some(next);
            }
            let Some(state) = point.capture_in_body() else {
                // A box or a display is open here. Try again after it.
                return Some(reached);
            };
            inputs.push(Rc::new(journal.checkpoint()?));
            let in_document = reached > document;
            let limit = if in_document {
                MAX_BODIES
            } else {
                MAX_PREAMBLES
            };
            let same = |old: &Point| old.in_document == in_document;
            if points.iter().filter(|old| same(old)).count() >= limit
                && let Some(oldest) = points.iter().position(same)
            {
                points.remove(oldest);
            }
            points.push(Point {
                clock,
                state,
                inputs: inputs.clone(),
                in_document,
            });
            while offsets.front().is_some_and(|at| *at <= reached) {
                offsets.pop_front();
            }
            offsets.front().copied()
        });
    }
}

fn common_prefix(old: &[u8], new: &[u8]) -> usize {
    const BLOCK: usize = 64;
    let blocks = old.chunks_exact(BLOCK).zip(new.chunks_exact(BLOCK));
    let start = BLOCK * blocks.take_while(|(old, new)| old == new).count();
    let rest = old[start..].iter().zip(&new[start..]);
    start + rest.take_while(|(old, new)| old == new).count()
}

fn line_start(bytes: &[u8], at: usize) -> usize {
    let line_break = bytes[..at].iter().rposition(|byte| *byte == b'\n');
    line_break.map_or(0, |at| at + 1)
}

/// The start of the paragraph around an offset after `first`, which starts the
/// document text.
fn paragraph_start(bytes: &[u8], first: usize, at: usize) -> usize {
    let mut start = line_start(bytes, at);
    while start > first {
        let previous = line_start(bytes, start - 1);
        if bytes[previous..start].trim_ascii().is_empty() {
            return start;
        }
        start = previous;
    }
    first
}

/// Ascending places to capture: the end of the preamble, the paragraph and the
/// line of the edit, and the paragraphs that divide a long document.
fn capture_offsets(bytes: &[u8], document: usize, edit: Option<usize>) -> Vec<usize> {
    let mut offsets = vec![document];
    offsets.extend(edit.map(|at| line_start(bytes, at)));
    let line = bytes[document..].iter().position(|byte| *byte == b'\n');
    let first = line.map_or(bytes.len(), |line| document + line + 1);
    if let Some(at) = edit
        && at >= first
    {
        offsets.push(paragraph_start(bytes, first, at));
    }
    let part = ((bytes.len() - first) / PARTS).max(MIN_PART_BYTES);
    let parts = (first..bytes.len()).step_by(part);
    offsets.extend(parts.map(|at| paragraph_start(bytes, first, at)));
    // The start needs no state.
    offsets.retain(|at| *at != 0);
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}

#[test]
fn captures_surround_edits_and_divide_the_document() {
    let text = b"\\begin{document}\nfirst\n \r\nsecond\nline\n\nthird";
    for (at, start) in [(18, 17), (22, 17), (28, 26), (35, 26), (text.len(), 39)] {
        assert_eq!(paragraph_start(text, 17, at), start, "{at}");
    }
    assert_eq!(capture_offsets(text, 0, None), [17]);
    assert_eq!(capture_offsets(text, 0, Some(4)), [17]);
    assert_eq!(capture_offsets(text, 0, Some(35)), [17, 26, 33]);
    assert_eq!(capture_offsets(text, 26, Some(24)), [23, 26, 33]);
    assert_eq!(capture_offsets(&text[..16], 0, Some(9)), []);
    let long = ["\\begin{document}\n", &"x\n\n".repeat(20_000)].concat();
    let offsets = capture_offsets(long.as_bytes(), 0, None);
    assert!((PARTS..=PARTS + 1).contains(&offsets.len()));
    assert!(offsets.iter().all(|at| (at - 17) % 3 == 0));
    let long = [b'x'; 200];
    assert_eq!(common_prefix(&long, &long[..150]), 150);
    let mut other = long;
    other[130] = b'y';
    assert_eq!(common_prefix(&long, &other), 130);
}
