//! Integer paragraph breaking over explicit TeX break opportunities.
//!
//! The caller supplies the category-aware horizontal list's metrics, including
//! paragraph-end glue, and has already decided which discretionary breaks exist
//! in this pass. No tokenization, hyphenation, glue-order coercion or box copying
//! happens here. Background metrics contain left/right skips and, on an
//! emergency pass, the additional finite stretch.

use super::CANCELLATION_INTERVAL;
use std::fmt;

const INFINITE_BADNESS: u16 = 10_000;
const OVERFULL_BADNESS: u16 = 10_001;
const INFINITE_PENALTY: i64 = 10_000;
const AWFUL_BAD: i64 = 0x3fff_ffff;

/// Natural scaled-point width, normal/fil/fill/filll stretch, and finite shrink.
/// Signed quantities are preserved: negative glue is legal TeX input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Widths {
    pub width: i64,
    pub stretch: [i64; 4],
    pub shrink: i64,
}

impl Widths {
    pub const ZERO: Self = Self {
        width: 0,
        stretch: [0; 4],
        shrink: 0,
    };

    #[inline(always)]
    pub fn checked_add(self, other: Self) -> Result<Self, LineBreakError> {
        let mut result = Self {
            width: add(self.width, other.width)?,
            shrink: add(self.shrink, other.shrink)?,
            ..Self::ZERO
        };
        for (result, (left, right)) in result
            .stretch
            .iter_mut()
            .zip(self.stretch.into_iter().zip(other.stretch))
        {
            *result = add(left, right)?;
        }
        Ok(result)
    }

    #[inline(always)]
    pub fn checked_sub(self, other: Self) -> Result<Self, LineBreakError> {
        let mut result = Self {
            width: subtract(self.width, other.width)?,
            shrink: subtract(self.shrink, other.shrink)?,
            ..Self::ZERO
        };
        for (result, (left, right)) in result
            .stretch
            .iter_mut()
            .zip(self.stretch.into_iter().zip(other.stretch))
        {
            *result = subtract(left, right)?;
        }
        Ok(result)
    }
}

/// A possible break immediately before `nodes[at]`.
///
/// A line following this break begins at `nodes[next]` with `post` added. The
/// line ending here includes `pre`, but not the unbroken material starting at
/// `at`. Thus a discretionary's replacement nodes belong in `nodes[at..next]`;
/// its pre- and post-break lists belong in these explicit additions.
///
/// Penalties >=10000 prohibit a break; penalties <=-10000 force it. A final
/// break is also treated as hyphenated for TeX's final-hyphen demerits.
#[derive(Clone, Copy, Debug)]
pub struct Breakpoint {
    pub at: usize,
    pub next: usize,
    pub pre: Widths,
    pub post: Widths,
    pub penalty: i64,
    pub hyphenated: bool,
    pub final_break: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineGeometry {
    pub indent: i64,
    pub width: i64,
}

/// Shapes use actual TeX line numbers, including `initial_line`/prevgraf.
#[derive(Clone, Debug)]
pub enum LineShape {
    Constant {
        width: i64,
    },
    Hanging {
        width: i64,
        indent: i64,
        after: i64,
    },
    /// Entry one describes line one; the final entry repeats indefinitely.
    Explicit(Vec<LineGeometry>),
}

impl LineShape {
    #[inline(always)]
    pub fn at(&self, line_number: usize) -> Result<LineGeometry, LineBreakError> {
        if line_number == 0 {
            return Err(LineBreakError::InvalidInput("line numbers start at one"));
        }
        match self {
            Self::Constant { width } => Ok(LineGeometry {
                indent: 0,
                width: *width,
            }),
            Self::Hanging {
                width, indent: 0, ..
            } => Ok(LineGeometry {
                indent: 0,
                width: *width,
            }),
            Self::Hanging {
                width,
                indent,
                after,
            } => {
                let count = after
                    .checked_abs()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(LineBreakError::ArithmeticOverflow("hanging line count"))?;
                let hanging = if *after < 0 {
                    line_number <= count
                } else {
                    line_number > count
                };
                if hanging {
                    Ok(LineGeometry {
                        indent: (*indent).max(0),
                        width: subtract(
                            *width,
                            indent
                                .checked_abs()
                                .ok_or(LineBreakError::ArithmeticOverflow("hanging indentation"))?,
                        )?,
                    })
                } else {
                    Ok(LineGeometry {
                        indent: 0,
                        width: *width,
                    })
                }
            }
            Self::Explicit(lines) => lines
                .get((line_number - 1).min(lines.len().saturating_sub(1)))
                .copied()
                .ok_or(LineBreakError::InvalidInput("empty paragraph shape")),
        }
    }

    fn last_special_line(&self) -> Result<usize, LineBreakError> {
        match self {
            Self::Constant { .. } | Self::Hanging { indent: 0, .. } => Ok(0),
            Self::Hanging { after, .. } => after
                .checked_abs()
                .and_then(|value| usize::try_from(value).ok())
                .ok_or(LineBreakError::ArithmeticOverflow("hanging line count")),
            Self::Explicit(lines) if !lines.is_empty() => Ok(lines.len() - 1),
            Self::Explicit(_) => Err(LineBreakError::InvalidInput("empty paragraph shape")),
        }
    }
}

/// Resource ceilings never cause approximate or greedy line selection.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_nodes: usize,
    pub max_breakpoints: usize,
    pub max_active: usize,
    pub max_passive: usize,
    pub max_evaluations: usize,
    pub max_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_nodes: 1_000_000,
            max_breakpoints: 262_144,
            max_active: 65_536,
            max_passive: 1_000_000,
            max_evaluations: 16_000_000,
            max_lines: 65_535,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Parameters {
    pub shape: LineShape,
    pub background: Widths,
    pub last_line_fit: i64,
    pub threshold: i64,
    pub final_pass: bool,
    pub line_penalty: i64,
    pub double_hyphen_demerits: i64,
    pub final_hyphen_demerits: i64,
    pub adjacent_fitness_demerits: i64,
    pub looseness: i64,
    pub initial_line: usize,
    pub limits: Limits,
}

/// Integer-parameter defaults follow INITEX. A restored format supplies its own
/// current paragraph parameters; plain TeX, for example, assigns other values.
impl Default for Parameters {
    fn default() -> Self {
        Self {
            shape: LineShape::Constant { width: 0 },
            background: Widths::ZERO,
            last_line_fit: 0,
            threshold: 10_000,
            final_pass: true,
            line_penalty: 0,
            double_hyphen_demerits: 0,
            final_hyphen_demerits: 0,
            adjacent_fitness_demerits: 0,
            looseness: 0,
            initial_line: 1,
            limits: Limits::default(),
        }
    }
}

/// Numeric values follow the ordering in TeX paragraph tracing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fitness {
    VeryLoose = 0,
    Loose = 1,
    Decent = 2,
    Tight = 3,
}

#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub breakpoint: usize,
    pub line_number: usize,
    pub geometry: LineGeometry,
    pub shortfall: i64,
    pub badness: u16,
    pub fitness: Fitness,
    /// This line's contribution, before the predecessor's total is added.
    pub demerits: i64,
    pub total_demerits: i64,
    /// TeX's final-pass rescue; this line contributes zero demerits.
    pub artificial: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Statistics {
    pub evaluations: usize,
    pub peak_active: usize,
    pub passive_states: usize,
}

#[derive(Clone, Debug)]
pub struct ParagraphBreaks {
    pub lines: Vec<Line>,
    /// Change to the winning final fill's natural width, removing its stretch.
    pub par_fill_adjustment: Option<i64>,
    pub total_demerits: i64,
    pub actual_looseness: i64,
    pub statistics: Statistics,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineBreakError {
    Cancelled,
    InvalidInput(&'static str),
    ArithmeticOverflow(&'static str),
    LimitExceeded(&'static str),
    AllocationFailed,
    /// The caller may insert discretionary opportunities or try its next pass.
    NoFeasibleSolution,
}

impl fmt::Display for LineBreakError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("TeX execution cancelled"),
            Self::InvalidInput(message) => {
                write!(formatter, "invalid paragraph metrics: {message}")
            }
            Self::ArithmeticOverflow(message) => {
                write!(formatter, "paragraph arithmetic overflow: {message}")
            }
            Self::LimitExceeded(message) => {
                write!(formatter, "paragraph limit exceeded: {message}")
            }
            Self::AllocationFailed => formatter.write_str("unable to allocate paragraph state"),
            Self::NoFeasibleSolution => formatter.write_str("no feasible line breaks in this pass"),
        }
    }
}

impl std::error::Error for LineBreakError {}

#[derive(Clone, Copy)]
struct Active {
    next: usize,
    post: Option<std::num::NonZeroUsize>,
    fit: LineFit,
    line: usize,
    fitness: Fitness,
    hyphenated: bool,
    demerits: i64,
    passive: Option<usize>,
}

#[derive(Clone, Copy)]
struct Passive {
    previous: Option<usize>,
    line: Line,
}

#[derive(Clone, Copy)]
struct Candidate {
    previous: Option<usize>,
    fit: LineFit,
    line: Line,
}

/// A feasible break is reported even if another predecessor wins its class.
/// Only breaks retained after fitness pruning get a serial number.
pub(super) enum BreakTrace<'a> {
    Feasible {
        breakpoint: &'a Breakpoint,
        via: usize,
        badness: Option<u16>,
        demerits: Option<i64>,
    },
    Retained {
        serial: usize,
        line: &'a Line,
        breakpoint: &'a Breakpoint,
        fit: Option<FitTrace>,
        previous: usize,
    },
}

pub(super) struct FitTrace {
    pub(super) shortfall: i64,
    pub(super) glue: i64,
}

#[derive(Clone, Copy)]
enum LineFit {
    None,
    Finite { shortfall: i64, glue: i64 },
    Adjusted { fill_delta: i64 },
}

impl LineFit {
    fn trace(self, shortfall: i64) -> FitTrace {
        match self {
            Self::None => FitTrace {
                shortfall: 0,
                glue: 0,
            },
            Self::Finite { shortfall, glue } => FitTrace { shortfall, glue },
            Self::Adjusted { fill_delta } => FitTrace {
                shortfall,
                glue: shortfall - fill_delta,
            },
        }
    }
}

struct LastLineFit {
    per_thousand: i64,
    fill: [i64; 3],
}

impl LastLineFit {
    fn new(parameters: &Parameters, nodes: &[Widths]) -> Option<Self> {
        if parameters.last_line_fit <= 0 || parameters.background.stretch[1..] != [0; 3] {
            return None;
        }
        let [_, fil, fill, filll] = nodes.last()?.stretch;
        let fill = [fil, fill, filll];
        fill.iter().any(|&v| v > 0).then_some(Self {
            per_thousand: parameters.last_line_fit.min(1000),
            fill,
        })
    }

    fn evaluate(
        &self,
        previous: LineFit,
        last: bool,
        shortfall: i64,
        widths: Widths,
    ) -> Result<(u16, Fitness, LineFit), LineBreakError> {
        if last
            && shortfall > 0
            && widths.stretch[1..] == self.fill
            && let LineFit::Finite {
                shortfall: prior,
                glue,
            } = previous
            && glue > 0
        {
            let available = if prior > 0 {
                widths.stretch[0]
            } else {
                widths.shrink
            };
            if available > 0 {
                let adjustment = self
                    .adjustment(prior, glue, available)
                    .clamp(-widths.shrink.max(0), shortfall);
                if adjustment != 0 {
                    let mut finite = widths;
                    finite.stretch[1..].fill(0);
                    let (badness, fitness) = classify(adjustment, finite)?;
                    return Ok((
                        badness,
                        fitness,
                        LineFit::Adjusted {
                            fill_delta: subtract(shortfall, adjustment)?,
                        },
                    ));
                }
            }
        }
        let (badness, fitness) = classify(shortfall, widths)?;
        // e-TeX prints finite shortfalls even without usable glue.
        let fit = if last || shortfall == 0 || (shortfall > 0 && widths.stretch[1..] != [0; 3]) {
            LineFit::None
        } else {
            LineFit::Finite {
                shortfall,
                glue: if shortfall < 0 {
                    widths.shrink
                } else {
                    widths.stretch[0]
                },
            }
        };
        Ok((badness, fitness, fit))
    }

    fn adjustment(&self, prior: i64, glue: i64, available: i64) -> i64 {
        // e-TeX rounds the two fractions separately. Overflow of the first
        // fraction saturates even when the second would bring it back in range.
        let denominator = i128::from(glue);
        let amount =
            (i128::from(available) * i128::from(prior).abs() + denominator / 2) / denominator;
        let limit = super::dimensions::MAX_DIMENSION;
        let scaled = if amount > i128::from(limit) {
            limit
        } else {
            (amount as i64 * self.per_thousand + 500) / 1000
        };
        scaled * prior.signum()
    }
}

#[derive(Default)]
pub(super) struct SolverScratch {
    prefix: Vec<Widths>,
    active: Vec<Active>,
    next: Vec<Active>,
    passive: Vec<Passive>,
    pub(super) lines: Vec<Line>,
}

// Retain at most 256 KiB per paragraph buffer, independent of the solver's work limits.
pub(super) fn clear_buffer<T>(values: &mut Vec<T>) {
    if values.capacity() * std::mem::size_of::<T>() > 256 * 1024 {
        *values = Vec::new();
    } else {
        values.clear();
    }
}

/// Solve one TeX paragraph-breaking pass using integer metrics and prefix sums.
///
/// `breakpoints` must be in nondecreasing `at` order. Its final entry must be a
/// forced final break at `nodes.len()`, with `next == nodes.len()`. The caller
/// includes paragraph-fill glue in `nodes`, and supplies discretionary-specific
/// `pre`/`post` metrics without changing the unbroken replacement metrics.
///
/// This follows TeX's active-state retirement, fitness pruning, tie order,
/// equivalent future-line classes, looseness and final-pass artificial demerits.
/// It does not silently switch algorithms when a resource limit is reached.
pub(super) fn solve(
    scratch: &mut SolverScratch,
    nodes: &[Widths],
    breakpoints: &[Breakpoint],
    parameters: &Parameters,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<ParagraphBreaks, LineBreakError> {
    solve_with_trace(
        scratch,
        nodes,
        breakpoints,
        parameters,
        cancelled,
        None::<fn(Option<usize>, usize, i64) -> Result<i64, LineBreakError>>,
        |_| Ok(()),
    )
}

pub(super) fn solve_with_trace(
    scratch: &mut SolverScratch,
    nodes: &[Widths],
    breakpoints: &[Breakpoint],
    parameters: &Parameters,
    cancelled: Option<&dyn Fn() -> bool>,
    adjust_shortfall: Option<impl Fn(Option<usize>, usize, i64) -> Result<i64, LineBreakError>>,
    trace: impl FnMut(BreakTrace<'_>) -> Result<(), LineBreakError>,
) -> Result<ParagraphBreaks, LineBreakError> {
    let result = solve_pass(
        scratch,
        nodes,
        breakpoints,
        parameters,
        cancelled,
        adjust_shortfall,
        trace,
    );
    clear_buffer(&mut scratch.prefix);
    clear_buffer(&mut scratch.active);
    clear_buffer(&mut scratch.next);
    clear_buffer(&mut scratch.passive);
    result
}

fn solve_pass(
    scratch: &mut SolverScratch,
    nodes: &[Widths],
    breakpoints: &[Breakpoint],
    parameters: &Parameters,
    cancelled: Option<&dyn Fn() -> bool>,
    adjust_shortfall: Option<impl Fn(Option<usize>, usize, i64) -> Result<i64, LineBreakError>>,
    mut trace: impl FnMut(BreakTrace<'_>) -> Result<(), LineBreakError>,
) -> Result<ParagraphBreaks, LineBreakError> {
    validate(nodes, breakpoints, parameters)?;
    let poll = || {
        if cancelled.is_some_and(|check| check()) {
            Err(LineBreakError::Cancelled)
        } else {
            Ok(())
        }
    };
    let SolverScratch {
        prefix,
        active,
        next,
        passive,
        lines,
    } = scratch;
    reserve(prefix, nodes.len() + 1)?;
    let mut cumulative = Widths::ZERO;
    prefix.push(cumulative);
    for chunk in nodes.chunks(CANCELLATION_INTERVAL) {
        poll()?;
        for &node in chunk {
            cumulative = cumulative.checked_add(node)?;
            prefix.push(cumulative);
        }
    }
    let last_special = parameters.shape.last_special_line()?;
    // A later hanging width may overflow. Keep the error until that line
    // is actually evaluated, after its budget and cancellation checks.
    let repeated = parameters.shape.at(usize::MAX);
    let has_background = parameters.background != Widths::ZERO;
    let last_line_fit = LastLineFit::new(parameters, nodes);
    reserve(active, 1)?;
    active.push(Active {
        next: 0,
        post: None,
        fit: LineFit::None,
        line: parameters.initial_line,
        fitness: Fitness::Decent,
        hyphenated: false,
        demerits: 0,
        passive: None,
    });
    // With one line class, starts are retained in input order. For an
    // unadjusted line with increasing starts and no higher-order stretch,
    // a later start can only increase the shortfall and reduce the stretch.
    // Bound each input so skipping a comparison cannot hide an overflow.
    let small = |w: Widths| {
        w.width.unsigned_abs() | w.stretch[0].unsigned_abs() | w.shrink.unsigned_abs() < (1 << 60)
    };
    let mut ordered = adjust_shortfall.is_none()
        && last_special == 0
        && parameters.looseness == 0
        && parameters.threshold < 10_000
        && small(parameters.background)
        && repeated
            .as_ref()
            .is_ok_and(|g| g.width.unsigned_abs() < 1 << 60);
    let mut last_start = Widths::ZERO;
    let limit = parameters.limits.max_evaluations;
    let mut next_check = if cancelled.is_some() { 0 } else { limit };
    let mut statistics = Statistics {
        peak_active: 1,
        ..Statistics::default()
    };
    for (index, breakpoint) in breakpoints.iter().enumerate() {
        if breakpoint.penalty >= INFINITE_PENALTY {
            continue;
        }
        let has_pre = breakpoint.pre != Widths::ZERO;
        // A one-based index keeps the zero-width fast path without borrowing this pass's input.
        let post = (breakpoint.post != Widths::ZERO)
            .then(|| std::num::NonZeroUsize::new(index + 1).unwrap());
        let end = prefix[breakpoint.at];
        if ordered {
            let start = prefix[breakpoint.next];
            ordered = post.is_none()
                && start.width >= last_start.width
                && start.stretch[0] >= last_start.stretch[0]
                && start.stretch[1..] == [0; 3]
                && small(start)
                && small(end)
                && small(breakpoint.pre);
            last_start = start;
        }
        next.clear();
        let mut live = active.len();
        let mut cursor = 0usize;
        while cursor < active.len() {
            let class = line_class(active[cursor].line, last_special, parameters.looseness);
            let mut minimum = AWFUL_BAD;
            let mut best: [Option<Candidate>; 4] = [None; 4];
            while cursor < active.len()
                && line_class(active[cursor].line, last_special, parameters.looseness) == class
            {
                if statistics.evaluations == next_check {
                    if next_check == limit {
                        return Err(LineBreakError::LimitExceeded("candidate evaluations"));
                    }
                    poll()?;
                    next_check = limit.min(next_check.saturating_add(CANCELLATION_INTERVAL));
                }
                statistics.evaluations += 1;
                let state = active[cursor];
                cursor += 1;
                let geometry = if state.line > last_special {
                    repeated.clone()?
                } else {
                    parameters.shape.at(state.line)?
                };
                let mut widths = end.checked_sub(prefix[state.next])?;
                if let Some(post) = state.post {
                    widths = widths.checked_add(breakpoints[post.get() - 1].post)?;
                }
                if has_pre {
                    widths = widths.checked_add(breakpoint.pre)?;
                }
                if has_background {
                    widths = widths.checked_add(parameters.background)?;
                }
                let mut shortfall = subtract(geometry.width, widths.width)?;
                if let Some(adjust) = &adjust_shortfall {
                    shortfall = adjust(
                        state.passive.map(|p| passive[p].line.breakpoint),
                        index,
                        shortfall,
                    )?;
                }
                let (badness, fitness, line_fit) = if let Some(adjust) = &last_line_fit {
                    adjust.evaluate(state.fit, breakpoint.final_break, shortfall, widths)?
                } else {
                    let (badness, fitness) = classify(shortfall, widths)?;
                    (badness, fitness, LineFit::None)
                };
                let retires = badness > INFINITE_BADNESS || breakpoint.penalty <= -INFINITE_PENALTY;
                let artificial =
                    retires && parameters.final_pass && minimum == AWFUL_BAD && live == 1;
                if retires {
                    live -= 1;
                } else {
                    push_active(next, state, parameters.limits.max_active)?;
                }
                if !artificial && i64::from(badness) > parameters.threshold.min(10_000) {
                    let tail = active.len() - cursor;
                    if ordered
                        && !retires
                        && shortfall > 0
                        && tail > 0
                        && tail <= next_check - statistics.evaluations
                    {
                        reserve(next, tail)?;
                        next.extend_from_slice(&active[cursor..]);
                        statistics.evaluations += tail;
                        cursor = active.len();
                    }
                    continue;
                }
                let demerits = if artificial {
                    0
                } else {
                    line_demerits(badness, fitness, state, breakpoint, parameters)?
                };
                trace(BreakTrace::Feasible {
                    breakpoint,
                    via: state.passive.map_or(0, |index| index + 1),
                    badness: (badness <= INFINITE_BADNESS).then_some(badness),
                    demerits: (!artificial).then_some(demerits),
                })?;
                let total = state
                    .demerits
                    .checked_add(demerits)
                    .ok_or(LineBreakError::ArithmeticOverflow("total demerits"))?;
                let fit = fitness as usize;
                if total >= AWFUL_BAD
                    || best[fit].is_some_and(|candidate| candidate.line.total_demerits < total)
                {
                    continue;
                }
                minimum = minimum.min(total);
                best[fit] = Some(Candidate {
                    previous: state.passive,
                    fit: line_fit,
                    line: Line {
                        breakpoint: index,
                        line_number: state.line,
                        geometry,
                        shortfall,
                        badness,
                        fitness,
                        demerits,
                        total_demerits: total,
                        artificial,
                    },
                });
            }
            if minimum < AWFUL_BAD {
                let cutoff = i128::from(minimum)
                    .checked_add(i128::from(parameters.adjacent_fitness_demerits).abs())
                    .unwrap_or(i128::MAX)
                    .min(i128::from(AWFUL_BAD - 1));
                for candidate in best.into_iter().flatten() {
                    if i128::from(candidate.line.total_demerits) > cutoff {
                        continue;
                    }
                    if live == parameters.limits.max_active {
                        return Err(LineBreakError::LimitExceeded("active states"));
                    }
                    if candidate.line.line_number - parameters.initial_line
                        >= parameters.limits.max_lines
                    {
                        return Err(LineBreakError::LimitExceeded("lines"));
                    }
                    if passive.len() == parameters.limits.max_passive {
                        return Err(LineBreakError::LimitExceeded("passive states"));
                    }
                    reserve(passive, 1)?;
                    let passive_index = passive.len();
                    passive.push(Passive {
                        previous: candidate.previous,
                        line: candidate.line,
                    });
                    trace(BreakTrace::Retained {
                        serial: passive.len(),
                        line: &candidate.line,
                        breakpoint,
                        fit: last_line_fit
                            .as_ref()
                            .map(|_| candidate.fit.trace(candidate.line.shortfall)),
                        previous: candidate.previous.map_or(0, |index| index + 1),
                    })?;
                    let state =
                        Active {
                            next: breakpoint.next,
                            post,
                            fit: candidate.fit,
                            line: candidate.line.line_number.checked_add(1).ok_or(
                                LineBreakError::ArithmeticOverflow("paragraph line number"),
                            )?,
                            fitness: candidate.line.fitness,
                            hyphenated: breakpoint.hyphenated || breakpoint.final_break,
                            demerits: candidate.line.total_demerits,
                            passive: Some(passive_index),
                        };
                    push_active(next, state, parameters.limits.max_active)?;
                    live += 1;
                    statistics.peak_active = statistics.peak_active.max(live);
                }
            }
        }
        std::mem::swap(active, next);
        statistics.peak_active = statistics.peak_active.max(active.len());
        if active.is_empty() {
            return Err(LineBreakError::NoFeasibleSolution);
        }
    }
    statistics.passive_states = passive.len();
    finish(active, passive, parameters, statistics, lines)
}

fn validate(
    nodes: &[Widths],
    breakpoints: &[Breakpoint],
    parameters: &Parameters,
) -> Result<(), LineBreakError> {
    if nodes.len() > parameters.limits.max_nodes || nodes.len() == usize::MAX {
        return Err(LineBreakError::LimitExceeded("input nodes"));
    }
    if breakpoints.len() > parameters.limits.max_breakpoints {
        return Err(LineBreakError::LimitExceeded("breakpoints"));
    }
    if parameters.initial_line == 0 {
        return Err(LineBreakError::InvalidInput("line numbers start at one"));
    }
    if parameters.limits.max_active == 0 {
        return Err(LineBreakError::LimitExceeded("active states"));
    }
    let Some(final_break) = breakpoints.last() else {
        return Err(LineBreakError::InvalidInput("missing final breakpoint"));
    };
    if !final_break.final_break
        || final_break.penalty > -INFINITE_PENALTY
        || final_break.at != nodes.len()
        || final_break.next != nodes.len()
    {
        return Err(LineBreakError::InvalidInput(
            "last breakpoint must force the end of the node list",
        ));
    }
    let mut previous = 0usize;
    for (index, breakpoint) in breakpoints.iter().enumerate() {
        if breakpoint.at < previous
            || breakpoint.at > breakpoint.next
            || breakpoint.next > nodes.len()
        {
            return Err(LineBreakError::InvalidInput(
                "breakpoints must be ordered and refer to valid node boundaries",
            ));
        }
        if breakpoint.final_break && index + 1 != breakpoints.len() {
            return Err(LineBreakError::InvalidInput("final breakpoint is not last"));
        }
        previous = breakpoint.at;
    }
    parameters.shape.at(parameters.initial_line)?;
    Ok(())
}

fn reserve<T>(values: &mut Vec<T>, count: usize) -> Result<(), LineBreakError> {
    values
        .try_reserve(count)
        .map_err(|_| LineBreakError::AllocationFailed)
}

#[inline(always)]
fn push_active(
    values: &mut Vec<Active>,
    state: Active,
    maximum: usize,
) -> Result<(), LineBreakError> {
    if values.len() == maximum {
        return Err(LineBreakError::LimitExceeded("active states"));
    }
    reserve(values, 1)?;
    values.push(state);
    Ok(())
}

fn add(left: i64, right: i64) -> Result<i64, LineBreakError> {
    left.checked_add(right)
        .ok_or(LineBreakError::ArithmeticOverflow("width sum"))
}

fn subtract(left: i64, right: i64) -> Result<i64, LineBreakError> {
    left.checked_sub(right)
        .ok_or(LineBreakError::ArithmeticOverflow("width difference"))
}

fn line_class(line: usize, last_special: usize, looseness: i64) -> usize {
    if looseness == 0 {
        line.min(last_special)
    } else {
        line
    }
}

/// TeX's deterministic integer approximation to 100(t/s)^3, capped at 10000.
/// Nonpositive available stretch/shrink yields infinite badness unless t=0.
pub fn badness(t: i64, s: i64) -> Result<u16, LineBreakError> {
    if t < 0 {
        return Err(LineBreakError::InvalidInput(
            "badness requires nonnegative excess",
        ));
    }
    if t == 0 {
        return Ok(0);
    }
    if s <= 0 {
        return Ok(INFINITE_BADNESS);
    }
    // TeX's thresholds keep t * 297 below 2^31. The cube below is
    // evaluated only for ratios in 0..=1290, even for i64::MAX input.
    let ratio = if t <= 7_230_584 {
        t * 297 / s
    } else if s >= 1_663_497 {
        t / (s / 297)
    } else {
        t
    };
    if ratio > 1290 {
        Ok(INFINITE_BADNESS)
    } else {
        Ok(((ratio * ratio * ratio + 131_072) / 262_144) as u16)
    }
}

#[inline(always)]
fn classify(shortfall: i64, widths: Widths) -> Result<(u16, Fitness), LineBreakError> {
    if shortfall > 0 {
        if widths.stretch[1..].iter().any(|&amount| amount != 0) {
            return Ok((0, Fitness::Decent));
        }
        let value = badness(shortfall, widths.stretch[0])?;
        Ok((
            value,
            if value > 99 {
                Fitness::VeryLoose
            } else if value > 12 {
                Fitness::Loose
            } else {
                Fitness::Decent
            },
        ))
    } else {
        let excess = shortfall
            .checked_neg()
            .ok_or(LineBreakError::ArithmeticOverflow("line excess"))?;
        let value = if excess > widths.shrink {
            OVERFULL_BADNESS
        } else {
            badness(excess, widths.shrink)?
        };
        Ok((
            value,
            if value > 12 {
                Fitness::Tight
            } else {
                Fitness::Decent
            },
        ))
    }
}

#[inline(always)]
fn line_demerits(
    badness: u16,
    fitness: Fitness,
    previous: Active,
    breakpoint: &Breakpoint,
    parameters: &Parameters,
) -> Result<i64, LineBreakError> {
    let base = i128::from(parameters.line_penalty) + i128::from(badness);
    let mut result = if base.abs() >= 10_000 {
        100_000_000
    } else {
        base * base
    };
    let penalty = i128::from(breakpoint.penalty);
    if penalty > 0 {
        result += penalty * penalty;
    } else if penalty > -10_000 {
        result -= penalty * penalty;
    }
    if (breakpoint.hyphenated || breakpoint.final_break) && previous.hyphenated {
        result += i128::from(if breakpoint.final_break {
            parameters.final_hyphen_demerits
        } else {
            parameters.double_hyphen_demerits
        });
    }
    if (i16::from(fitness as u8) - i16::from(previous.fitness as u8)).abs() > 1 {
        result += i128::from(parameters.adjacent_fitness_demerits);
    }
    i64::try_from(result).map_err(|_| LineBreakError::ArithmeticOverflow("line demerits"))
}

fn finish(
    active: &[Active],
    passive: &[Passive],
    parameters: &Parameters,
    statistics: Statistics,
    lines: &mut Vec<Line>,
) -> Result<ParagraphBreaks, LineBreakError> {
    let mut best = 0usize;
    for (index, state) in active.iter().enumerate().skip(1) {
        if state.demerits < active[best].demerits {
            best = index;
        }
    }
    let optimum_line = active[best].line;
    let mut actual_looseness = 0i64;
    if parameters.looseness != 0 {
        for (index, state) in active.iter().enumerate() {
            let difference = i64::try_from(
                i128::try_from(state.line).unwrap() - i128::try_from(optimum_line).unwrap(),
            )
            .map_err(|_| LineBreakError::ArithmeticOverflow("paragraph looseness"))?;
            if (difference < actual_looseness && parameters.looseness <= difference)
                || (difference > actual_looseness && parameters.looseness >= difference)
                || (difference == actual_looseness && state.demerits < active[best].demerits)
            {
                best = index;
                actual_looseness = difference;
            }
        }
        if actual_looseness != parameters.looseness && !parameters.final_pass {
            return Err(LineBreakError::NoFeasibleSolution);
        }
    }
    let state = active[best];
    let count = state.line - parameters.initial_line;
    reserve(lines, count)?;
    let mut cursor = state.passive;
    while let Some(index) = cursor {
        let entry = passive[index];
        lines.push(entry.line);
        cursor = entry.previous;
    }
    lines.reverse();
    Ok(ParagraphBreaks {
        lines: std::mem::take(lines),
        par_fill_adjustment: match state.fit {
            LineFit::Adjusted { fill_delta } => Some(fill_delta),
            _ => None,
        },
        total_demerits: state.demerits,
        actual_looseness,
        statistics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn discretionary_widths_and_penalties_survive_a_forced_break() {
        let nodes = [
            Widths {
                width: 11,
                shrink: 1,
                ..Widths::ZERO
            },
            Widths {
                width: 6,
                stretch: [4, 0, 0, 0],
                ..Widths::ZERO
            },
            Widths {
                width: 3,
                stretch: [0, 1, 0, 0],
                ..Widths::ZERO
            },
        ];
        let forced = Breakpoint {
            at: 2,
            next: 2,
            pre: Widths::ZERO,
            post: Widths::ZERO,
            penalty: -10_000,
            hyphenated: true,
            final_break: false,
        };
        let breaks = [
            Breakpoint {
                at: 1,
                next: 1,
                penalty: 5,
                post: Widths {
                    width: 1,
                    ..Widths::ZERO
                },
                ..forced
            },
            forced,
            Breakpoint {
                at: 3,
                next: 3,
                final_break: true,
                ..forced
            },
        ];
        let mut parameters = Parameters {
            shape: LineShape::Constant { width: 10 },
            threshold: 100,
            final_pass: false,
            adjacent_fitness_demerits: 7,
            double_hyphen_demerits: 11,
            final_hyphen_demerits: 13,
            ..Parameters::default()
        };
        let mut scratch = SolverScratch::default();
        let result = solve(&mut scratch, &nodes, &breaks, &parameters, None).unwrap();
        let lines: Vec<_> = result
            .lines
            .iter()
            .map(|line| {
                (
                    line.breakpoint,
                    line.shortfall,
                    line.badness,
                    line.fitness,
                    line.demerits,
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                (0, -1, 100, Fitness::Tight, 10_025),
                (1, 3, 42, Fitness::Loose, 1782),
                (2, 7, 0, Fitness::Decent, 13),
            ]
        );
        assert_eq!(result.total_demerits, 11_820);
        parameters.threshold = 99;
        assert_eq!(
            solve(&mut scratch, &nodes, &breaks, &parameters, None).unwrap_err(),
            LineBreakError::NoFeasibleSolution
        );
    }

    #[test]
    fn cancelled_and_limited_passes_leave_the_next_paragraph_independent() {
        let mut scratch = SolverScratch::default();
        let width = |width| Widths {
            width,
            ..Widths::ZERO
        };
        let nodes = [width(10), width(6)];
        let breaks = [
            Breakpoint {
                at: 1,
                next: 1,
                pre: Widths::ZERO,
                post: width(4),
                penalty: -10_000,
                hyphenated: true,
                final_break: false,
            },
            Breakpoint {
                at: 2,
                next: 2,
                pre: Widths::ZERO,
                post: Widths::ZERO,
                penalty: -10_000,
                hyphenated: true,
                final_break: true,
            },
        ];
        let mut parameters = Parameters {
            shape: LineShape::Constant { width: 10 },
            final_pass: false,
            threshold: 0,
            ..Parameters::default()
        };
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            polls.get() == 2
        };
        assert_eq!(
            solve(&mut scratch, &nodes, &breaks, &parameters, Some(&cancel)).unwrap_err(),
            LineBreakError::Cancelled
        );
        assert_eq!(polls.get(), 2);
        parameters.limits.max_passive = 1;
        assert_eq!(
            solve(&mut scratch, &nodes, &breaks, &parameters, None).unwrap_err(),
            LineBreakError::LimitExceeded("passive states")
        );
        parameters.limits.max_passive = 2;
        let result = solve(&mut scratch, &nodes, &breaks, &parameters, None).unwrap();
        assert_eq!(result.lines.len(), 2);
        assert_eq!(result.lines[1].shortfall, 0);
        assert_eq!(result.statistics.evaluations, 2);
        parameters.limits.max_evaluations = 1;
        assert_eq!(
            solve(&mut scratch, &nodes, &breaks, &parameters, None).unwrap_err(),
            LineBreakError::LimitExceeded("candidate evaluations")
        );
        let single = solve(
            &mut scratch,
            &[width(4), width(6)],
            &breaks[1..],
            &parameters,
            None,
        )
        .unwrap();
        assert_eq!(single.lines.len(), 1);
        assert_eq!(single.lines[0].shortfall, 0);
        assert_eq!(single.statistics.passive_states, 1);
    }
}
