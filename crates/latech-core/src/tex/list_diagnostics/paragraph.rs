//! e-TeX's incremental paragraph preview and line-break trace.

use super::{BoxNode, ListDisplay, TexEngine, print_scaled};
use crate::tex::diagnostics::diagnostic_literal_lf;
use crate::tex::line_break::{self, BreakTrace, LineBreakError, ParagraphBreaks, Parameters};
use crate::tex::parameters::{TRACING_LOST_CHARS, TRACING_PARAGRAPHS};
use crate::{CompileError, Origin};
use std::fmt::{self, Write};

pub(in crate::tex) enum Pass {
    First,
    Second,
    Emergency,
}

pub(in crate::tex) struct ParagraphTrace(Option<Trace>);

#[derive(Default)]
struct Trace {
    text: String,
    missing: Vec<MissingHyphen>,
}

struct MissingHyphen {
    word_start: usize,
    trace_end: usize,
    font: u16,
    ch: char,
    origin: Origin,
}

impl ParagraphTrace {
    pub(in crate::tex) fn new(engine: &TexEngine<'_>) -> Self {
        Self((engine.count_value(TRACING_PARAGRAPHS) > 0).then(Trace::default))
    }

    pub(in crate::tex) fn missing_hyphen(
        &mut self,
        engine: &mut TexEngine<'_>,
        word_start: usize,
        font: u16,
        ch: char,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let Some(trace) = self
            .0
            .as_mut()
            .filter(|_| matches!(engine.count_value(TRACING_LOST_CHARS), 1 | 2))
        else {
            return engine.report_missing_character(font, ch, origin);
        };
        trace.missing.try_reserve(1).map_err(|_| {
            engine
                .source_map
                .error(origin, "unable to allocate paragraph hyphen warning")
        })?;
        trace.missing.push(MissingHyphen {
            word_start,
            trace_end: 0,
            font,
            ch,
            origin,
        });
        Ok(())
    }

    pub(in crate::tex) fn solve(
        &mut self,
        engine: &TexEngine<'_>,
        pass: Pass,
        nodes: &[BoxNode],
        scratch: &mut crate::tex::paragraph::ParagraphScratch,
        parameters: &Parameters,
    ) -> Result<ParagraphBreaks, LineBreakError> {
        let widths = &scratch.widths;
        let breaks = &scratch.breaks;
        if self.0.is_none()
            && engine.count_value(crate::tex::parameters::PDF_PROTRUDE_CHARS) <= 1
            && engine.count_value(crate::tex::parameters::PDF_ADJUST_SPACING) <= 1
        {
            return line_break::solve(
                &mut scratch.solver,
                widths,
                breaks,
                parameters,
                engine.cancellation,
            );
        }
        let protrusion = engine.paragraph_protrusion(nodes, breaks)?;
        let expansion = engine.paragraph_expansion(nodes, breaks)?;
        let adjust = |previous, index, shortfall| {
            let shortfall = protrusion.adjust_shortfall(previous, index, shortfall)?;
            expansion.adjust_shortfall(previous, index, shortfall)
        };
        let Some(Trace { text, missing }) = &mut self.0 else {
            return line_break::solve_with_trace(
                &mut scratch.solver,
                widths,
                breaks,
                parameters,
                engine.cancellation,
                Some(adjust),
                |_| Ok(()),
            );
        };
        let mut display = ListDisplay {
            text: std::mem::take(text),
            ..ListDisplay::new(engine)
        };
        let limit = |_| LineBreakError::LimitExceeded("paragraph trace (1 MiB)");
        match pass {
            Pass::First => display.write_str("@firstpass"),
            // A negative pretolerance starts directly in the second pass.
            Pass::Second if display.text.is_empty() => Ok(()),
            Pass::Second => display.trace_line("@secondpass"),
            Pass::Emergency => display.trace_line("@emergencypass"),
        }
        .map_err(limit)?;
        // TeX hyphenates after scanning the preceding glue. Our paragraph
        // is rebuilt up front, so mark where each warning interrupts the trace.
        let warnings = match pass {
            Pass::Second => missing.as_mut_slice(),
            _ => &mut [],
        };
        let mut pending = warnings.iter_mut().peekable();
        let mut printed = 0;
        let mut font = (0, 0);
        let result = line_break::solve_with_trace(
            &mut scratch.solver,
            widths,
            breaks,
            parameters,
            engine.cancellation,
            Some(adjust),
            |event| {
                if let BreakTrace::Feasible { breakpoint, .. } = &event {
                    while let Some(warning) = pending.next_if(|w| w.word_start <= breakpoint.at) {
                        warning.trace_end = display.text.len();
                    }
                }
                display
                    .trace_break(event, nodes, &mut printed, &mut font)
                    .map_err(limit)
            },
        );
        for warning in pending {
            warning.trace_end = display.text.len();
        }
        *text = display.text;
        result
    }

    pub(in crate::tex) fn report(
        self,
        engine: &mut TexEngine<'_>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let Some(Trace { text, missing }) = self.0 else {
            return Ok(());
        };
        if missing.is_empty() {
            return engine.report_traced_diagnostic(text, false, origin);
        }
        let mut from = 0;
        for warning in missing {
            if from < warning.trace_end {
                engine.report_traced_diagnostic(
                    text[from..warning.trace_end].to_owned(),
                    false,
                    origin,
                )?;
            }
            engine.report_missing_character(warning.font, warning.ch, warning.origin)?;
            from = warning.trace_end;
            // Each diagnostic already starts on a new line.
            if text[from..].starts_with('\n') {
                from += 1;
            }
        }
        if from < text.len() {
            engine.report_traced_diagnostic(text[from..].to_owned(), false, origin)?;
        }
        Ok(())
    }
}

impl ListDisplay<'_, '_> {
    fn trace_line(&mut self, text: &str) -> fmt::Result {
        // print_nl starts a line only if the preview didn't already wrap.
        let newline = self.engine.integer_parameters[5];
        let tail = self
            .text
            .rsplit(|ch| ch == '\n' || i64::from(ch as u32) == newline)
            .next()
            .unwrap_or_default();
        if !self
            .engine
            .diagnostic_print_width(tail)
            .is_multiple_of(self.engine.max_print_line())
        {
            self.write_char('\n')?;
        }
        self.write_str(text)
    }

    fn trace_break(
        &mut self,
        event: BreakTrace<'_>,
        nodes: &[BoxNode],
        printed: &mut usize,
        font: &mut (u16, i16),
    ) -> fmt::Result {
        match event {
            BreakTrace::Feasible {
                breakpoint,
                via,
                badness,
                demerits,
            } => {
                let end = (breakpoint.at + 1).min(nodes.len());
                if *printed < end {
                    self.trace_line("")?;
                    let start = self.text.len();
                    self.short_list(nodes[*printed..end].iter(), font)?;
                    if self.text[start..].contains('\n') {
                        let preview = self.text.split_off(start);
                        self.write_str(&diagnostic_literal_lf(
                            preview,
                            self.engine.integer_parameters[5],
                        ))?;
                    }
                    *printed = end;
                }
                self.trace_line("@")?;
                match nodes.get(breakpoint.at) {
                    None => self.escaped("par")?,
                    Some(BoxNode::Glue { .. }) => {}
                    Some(BoxNode::Penalty { .. }) => self.escaped("penalty")?,
                    Some(BoxNode::Discretionary { .. }) => self.escaped("discretionary")?,
                    Some(BoxNode::Kern { .. }) => self.escaped("kern")?,
                    Some(BoxNode::MathBoundary { .. }) => self.escaped("math")?,
                    _ => unreachable!("paragraph break node"),
                }
                write!(self, " via @@{via} b=")?;
                match badness {
                    Some(value) => write!(self, "{value}")?,
                    None => self.write_char('*')?,
                }
                write!(self, " p={} d=", breakpoint.penalty.max(-10_000))?;
                match demerits {
                    Some(value) => write!(self, "{value}"),
                    None => self.write_char('*'),
                }
            }
            BreakTrace::Retained {
                serial,
                line,
                breakpoint,
                fit,
                previous,
            } => {
                self.trace_line("@@")?;
                let suffix = if breakpoint.hyphenated || breakpoint.final_break {
                    "-"
                } else {
                    ""
                };
                write!(
                    self,
                    "{serial}: line {}.{}{suffix} t={}",
                    line.line_number, line.fitness as u8, line.total_demerits
                )?;
                if let Some(fit) = fit {
                    let label = if breakpoint.final_break { 'a' } else { 'g' };
                    write!(
                        self,
                        " s={} {label}={}",
                        print_scaled(fit.shortfall),
                        print_scaled(fit.glue)
                    )?;
                }
                write!(self, " -> @@{previous}")
            }
        }
    }
}
