//! Read-only inspection of the live semantic lists and retained box graphs.

use super::boxes::{BoxKind, BoxNode, Builder, GlueKind, GlueSign, KernKind, SemanticMode, TexBox};
use super::diagnostics::MAX_DIAGNOSTIC_BYTES;
use super::dimensions::{Glue, print_scaled};
use super::leaders::{LeaderBody, LeaderKind};
use super::page_break::{AWFUL_BAD, PageActivity, PageTrace};
use super::paragraph::Language;
use super::parameters::{SHOW_BOX_BREADTH, SHOW_BOX_DEPTH};
use super::primitives::Command;
use super::specials::SpecialText;
use super::streams::{DeferredOutput, source_output_stream};
use super::{TexEngine, TexToken};
use crate::{CompileError, Origin, Span};
use std::fmt::{self, Write};

mod math;
pub(super) mod paragraph;

const MAX_DISPLAY_DEPTH: i64 = 64;

pub(super) fn shipout_number(counts: &[i64; 10]) -> String {
    let last = counts.iter().rposition(|&n| n != 0).unwrap_or(0);
    let mut number = format!("[{}", counts[0]);
    for count in counts[..=last].iter().skip(1) {
        write!(number, ".{count}").expect("writing to a string");
    }
    number.push(']');
    number
}

fn write_page_totals(out: &mut impl Write, dimension: impl Fn(usize) -> i64) -> fmt::Result {
    out.write_str(&print_scaled(dimension(1)))?;
    for (index, unit) in [(2, ""), (3, "fil"), (4, "fill"), (5, "filll"), (6, "")] {
        let value = dimension(index);
        if value != 0 {
            let sign = if index == 6 { "minus" } else { "plus" };
            write!(out, " {sign} {}{unit}", print_scaled(value))?;
        }
    }
    Ok(())
}

fn write_page_cost(out: &mut impl Write, value: i64) -> fmt::Result {
    if value == AWFUL_BAD {
        out.write_char('*')
    } else {
        write!(out, "{value}")
    }
}

impl fmt::Display for PageTrace<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Specs { goal, max_depth } => write!(
                out,
                "%% goal height={}, max depth={}",
                print_scaled(goal),
                print_scaled(max_depth),
            ),
            Self::Break {
                so_far,
                badness,
                penalty,
                cost,
                best,
            } => {
                out.write_str("% t=")?;
                write_page_totals(out, |index| so_far[index])?;
                write!(out, " g={} b=", print_scaled(so_far[0]))?;
                write_page_cost(out, badness)?;
                write!(out, " p={penalty} c=")?;
                write_page_cost(out, cost)?;
                if best {
                    out.write_char('#')?;
                }
                Ok(())
            }
            Self::Split {
                class,
                target,
                accepted,
                penalty,
            } => write!(
                out,
                "% split{class} to {},{} p={penalty}",
                print_scaled(target),
                print_scaled(accepted),
            ),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum ModeEntry {
    #[default]
    Outer,
    Input(usize),
    Pseudo(usize),
}

#[derive(Clone, Copy)]
pub(super) enum PackingLocation {
    Explicit,
    Paragraph(ModeEntry),
    Alignment(ModeEntry),
}

pub(super) enum PackingProblem {
    Overfull(i64),
    Tight(i64),
    Stretched(i64),
    Directions { missing: usize, extra: usize },
}

impl PackingProblem {
    fn title(self, kind: BoxKind) -> String {
        let (name, dimension) = match kind {
            BoxKind::Horizontal => (r"\hbox", "wide"),
            BoxKind::Vertical | BoxKind::Top => (r"\vbox", "high"),
        };
        match self {
            Self::Overfull(excess) => {
                format!(
                    "Overfull {name} ({}pt too {dimension})",
                    print_scaled(excess)
                )
            }
            Self::Tight(badness) => format!("Tight {name} (badness {badness})"),
            Self::Stretched(badness) => {
                let kind = if badness > 100 { "Underfull" } else { "Loose" };
                format!("{kind} {name} (badness {badness})")
            }
            Self::Directions { missing, extra } => {
                format!(r"\endL or \endR problem ({missing} missing, {extra} extra)")
            }
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn current_mode_entry(&self) -> ModeEntry {
        if let Some(input) = &self.pseudo_input {
            ModeEntry::Pseudo(input.line)
        } else {
            ModeEntry::Input(
                self.source_base + self.input_line.map_or(self.cursor, |line| line.end),
            )
        }
    }

    fn mode_entry_line(&self, entry: ModeEntry) -> Option<usize> {
        match entry {
            ModeEntry::Outer => Some(0),
            ModeEntry::Input(at) => self
                .source_map
                .locate_display(Span { start: at, end: at })
                .map(|(file, local)| {
                    let mut line = 1;
                    let mut previous_cr = false;
                    for byte in file.text.as_bytes()[..local.start].iter().copied() {
                        line += usize::from(byte == b'\r' || byte == b'\n' && !previous_cr);
                        previous_cr = byte == b'\r';
                    }
                    line
                }),
            ModeEntry::Pseudo(line) => Some(line),
        }
    }

    pub(super) fn report_packing_problem(
        &mut self,
        value: &TexBox,
        problem: PackingProblem,
        location: PackingLocation,
        pending_ends: usize,
    ) -> Result<(), CompileError> {
        let problem = problem.title(value.kind);
        let mut preview = ListDisplay::new(self);
        let mut details = ListDisplay::new(self);
        let start = match location {
            PackingLocation::Explicit => None,
            PackingLocation::Paragraph(entry) => {
                self.mode_entry_line(entry).map(|line| ("paragraph", line))
            }
            PackingLocation::Alignment(entry) => {
                self.mode_entry_line(entry).map(|line| ("alignment", line))
            }
        };
        let line = self.line_at_checkpoint(self.input_line_checkpoint());
        preview.text = if self.page.output_active {
            format!(r"{problem} has occurred while \output is active")
        } else if let Some((kind, start)) = start {
            format!("{problem} in {kind} at lines {start}--{line}")
        } else {
            format!("{problem} detected at line {line}")
        };
        let nodes = value.diagnostic_nodes(pending_ends);
        let summary = if value.kind == BoxKind::Horizontal {
            preview
                .node_line()
                .and_then(|_| preview.short_list(nodes.clone(), &mut (0, 0)))
        } else {
            Ok(())
        };
        summary
            .and_then(|_| details.single_box_nodes(value, nodes))
            .map_err(|_| {
                self.source_map
                    .error(value.origin, "TeX list diagnostic exceeds 1 MiB")
            })?;
        let (preview, details) = (preview.text, details.text);
        self.report_packing_trace(value, preview, details)
    }

    pub(super) fn execute_list_show(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let index = if command == Command::Showbox {
            Some(self.read_box_index(origin)?)
        } else {
            None
        };
        let mut display = ListDisplay::new(self);
        let result = if let Some(index) = index {
            display.register(index)
        } else {
            let page = self
                .page
                .builder
                .activity_lists(|class| self.count_value(u16::from(class)), origin)
                .map_err(|error| self.source_map.error(error.origin, error.message))?;
            display.activities(page)
        };
        result.map_err(|_| {
            self.source_map
                .error(origin, "TeX list diagnostic exceeds 1 MiB")
        })?;
        self.report_list_show(display.text, origin)
    }

    pub(super) fn shipped_box_diagnostic(
        &self,
        value: &TexBox,
        number: &str,
        origin: Origin,
    ) -> Result<String, CompileError> {
        let mut display = ListDisplay::new(self);
        write!(display, "Completed box being shipped out {number}")
            .and_then(|_| display.single_box(value))
            .map_err(|_| {
                self.source_map
                    .error(origin, "TeX list diagnostic exceeds 1 MiB")
            })?;
        Ok(display.text)
    }

    pub(super) fn deleted_discretionary_diagnostic(
        &self,
        nodes: &[BoxNode],
        origin: Origin,
    ) -> Result<String, CompileError> {
        let mut display = ListDisplay::new(self);
        display
            .write_str("The following discretionary sublist has been deleted:")
            .and_then(|_| display.nodes(nodes))
            .map_err(|_| {
                self.source_map
                    .error(origin, "TeX list diagnostic exceeds 1 MiB")
            })?;
        Ok(display.text)
    }

    pub(super) fn deleted_box_diagnostic(
        &self,
        value: &TexBox,
        origin: Origin,
    ) -> Result<String, CompileError> {
        let mut display = ListDisplay::new(self);
        display
            .write_str("The following box has been deleted:")
            .and_then(|_| display.single_box(value))
            .map_err(|_| {
                self.source_map
                    .error(origin, "TeX list diagnostic exceeds 1 MiB")
            })?;
        Ok(display.text)
    }
}

struct ListDisplay<'engine, 'source> {
    engine: &'engine TexEngine<'source>,
    text: String,
    prefix: String,
    escape: String,
    depth: i64,
    breadth: usize,
}

impl Write for ListDisplay<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > MAX_DIAGNOSTIC_BYTES - self.text.len() {
            return Err(fmt::Error);
        }
        self.text.push_str(text);
        Ok(())
    }
}

impl<'engine, 'source> ListDisplay<'engine, 'source> {
    fn new(engine: &'engine TexEngine<'source>) -> Self {
        let breadth = engine.count_value(SHOW_BOX_BREADTH);
        Self {
            engine,
            text: String::new(),
            prefix: String::new(),
            escape: engine.escape_prefix(),
            depth: engine.count_value(SHOW_BOX_DEPTH).min(MAX_DISPLAY_DEPTH),
            breadth: usize::try_from(breadth)
                .ok()
                .filter(|&value| value != 0)
                .unwrap_or(5),
        }
    }

    fn register(&mut self, index: u16) -> fmt::Result {
        write!(self, "> \\box{index}=")?;
        if let Some(value) = self.engine.boxes.registers.get(&index) {
            self.single_box(value)
        } else {
            self.write_str("void")
        }
    }

    fn single_box(&mut self, value: &TexBox) -> fmt::Result {
        self.single_box_nodes(value, value.nodes.iter())
    }

    fn single_box_nodes<'a>(
        &mut self,
        value: &TexBox,
        nodes: impl Iterator<Item = &'a BoxNode>,
    ) -> fmt::Result {
        if self.depth < 0 {
            self.write_str(" []")
        } else {
            self.node_line()?;
            self.box_value_nodes(value, 0, nodes)
        }
    }

    fn activities(&mut self, activity: PageActivity<'_>) -> fmt::Result {
        for list in self.engine.math.activities() {
            self.math_activity(list)?;
        }
        let in_output = self.engine.page.output_active;
        let mut languages = self.engine.boxes.paragraphs.languages();
        for (index, builder) in self.engine.boxes.active.iter().enumerate().rev() {
            self.suspended_math_at(index + 1, in_output)?;
            let language = if builder.paragraph {
                languages.next().copied()
            } else {
                None
            };
            self.builder(builder, language)?;
        }
        self.suspended_math_at(0, in_output)?;
        if in_output {
            self.mode(
                SemanticMode::InternalVertical,
                self.engine.page.output_mode_entry,
                None,
            )?;
            self.write_str(" (\\output routine)")?;
            self.nodes(&self.engine.page.output_nodes)?;
            self.vertical_aux(
                self.engine.source_prevdepth(),
                self.engine.page.output_prev_graf,
            )?;
            self.suspended_math_at(0, false)?;
        }
        if let Some(builder) = &self.engine.boxes.paragraphs.suspended {
            self.builder(builder, languages.next().copied())?;
        }
        self.mode(SemanticMode::Vertical, ModeEntry::Outer, None)?;
        let page = if in_output {
            self.engine.page.held_insertions.as_slice()
        } else {
            activity.page
        };
        if !page.is_empty() {
            self.write_str("\n### current page:")?;
            if in_output {
                self.write_str(" (held over for next output)")?;
            }
            self.nodes(page)?;
            if let Some(totals) = activity.totals {
                self.write_str("\ntotal height ")?;
                write_page_totals(self, |index| totals[index])?;
                write!(self, "\n goal height {}", print_scaled(totals[0]))?;
                for insertion in activity.insertions {
                    self.write_char('\n')?;
                    self.escaped("insert")?;
                    write!(
                        self,
                        "{} adds {}",
                        insertion.class,
                        print_scaled(insertion.added)
                    )?;
                    if let Some(ordinal) = insertion.split {
                        write!(self, ", #{ordinal} might split")?;
                    }
                }
            }
        }
        if !activity.pending.is_empty() {
            self.write_str("\n### recent contributions:")?;
            self.nodes(activity.pending)?;
        }
        self.vertical_aux(self.engine.page.prevdepth, self.engine.page.prev_graf)
    }

    fn suspended_math_at(&mut self, box_depth: usize, in_output: bool) -> fmt::Result {
        for list in self.engine.math.suspended_activities(box_depth, in_output) {
            self.math_activity(list)?;
        }
        Ok(())
    }

    fn builder(&mut self, builder: &Builder, language: Option<Language>) -> fmt::Result {
        let mode = if builder.paragraph {
            SemanticMode::Horizontal
        } else if builder.kind == BoxKind::Horizontal {
            SemanticMode::RestrictedHorizontal
        } else {
            SemanticMode::InternalVertical
        };
        self.mode(mode, builder.mode_entry, language)?;
        self.nodes(&builder.nodes)?;
        if builder.kind == BoxKind::Horizontal {
            write!(self, "\nspacefactor {}", builder.spacefactor)?;
            if builder.paragraph && builder.language > 0 {
                write!(self, ", current language {}", builder.language)?;
            }
            Ok(())
        } else {
            self.vertical_aux(builder.prevdepth, builder.prev_graf)
        }
    }

    fn mode(
        &mut self,
        mode: SemanticMode,
        entry: ModeEntry,
        language: Option<Language>,
    ) -> fmt::Result {
        write!(self, "\n### {} mode", mode.name())?;
        let line = self.engine.mode_entry_line(entry);
        if let Some(line) = line {
            write!(self, " entered at line {line}")?;
        }
        if let Some(language) = language
            && (language.language, language.left_min, language.right_min) != (0, 2, 3)
        {
            write!(
                self,
                " (language{}:hyphenmin{},{})",
                language.language, language.left_min, language.right_min
            )?;
        }
        Ok(())
    }

    fn vertical_aux(&mut self, prevdepth: i64, lines: i64) -> fmt::Result {
        self.write_str("\nprevdepth ")?;
        if prevdepth <= -65_536_000 {
            self.write_str("ignored")?;
        } else {
            self.write_str(&print_scaled(prevdepth))?;
        }
        if lines != 0 {
            let plural = if lines == 1 { "" } else { "s" };
            write!(self, ", prevgraf {lines} line{plural}")?;
        }
        Ok(())
    }

    fn nodes<'a>(&mut self, nodes: impl IntoIterator<Item = &'a BoxNode>) -> fmt::Result {
        let nodes = nodes.into_iter().flat_map(|node| {
            let replace: &[BoxNode] = match node {
                BoxNode::Discretionary { replace, .. } => replace,
                _ => &[],
            };
            std::iter::once(node).chain(replace)
        });
        self.list(nodes, Self::node)
    }

    fn list<T>(
        &mut self,
        items: impl Iterator<Item = T>,
        mut show: impl FnMut(&mut Self, T) -> fmt::Result,
    ) -> fmt::Result {
        for (index, item) in items.enumerate() {
            if self.prefix.len() as i64 > self.depth {
                return self.write_str(" []");
            }
            self.node_line()?;
            if index == self.breadth {
                return self.write_str("etc.");
            }
            show(self, item)?;
        }
        Ok(())
    }

    fn node_line(&mut self) -> fmt::Result {
        if self.prefix.len() + 1 > MAX_DIAGNOSTIC_BYTES - self.text.len() {
            return Err(fmt::Error);
        }
        self.text.push('\n');
        self.text.push_str(&self.prefix);
        Ok(())
    }

    fn nested(&mut self, marker: char, show: impl FnOnce(&mut Self) -> fmt::Result) -> fmt::Result {
        self.prefix.push(marker);
        let result = show(self);
        self.prefix.pop();
        result
    }

    fn escaped(&mut self, name: &str) -> fmt::Result {
        if self.escape.len() > MAX_DIAGNOSTIC_BYTES - self.text.len() {
            return Err(fmt::Error);
        }
        self.text.push_str(&self.escape);
        self.write_str(name)
    }

    fn glyph_font(&mut self, font: u16, expansion: i16) -> fmt::Result {
        self.escaped(self.engine.font_identifier(font))?;
        if expansion != 0 {
            write!(self, " ({expansion:+})")?;
        }
        Ok(())
    }

    fn short_list<'a>(
        &mut self,
        nodes: impl Iterator<Item = &'a BoxNode>,
        font: &mut (u16, i16),
    ) -> fmt::Result {
        for node in nodes {
            match node {
                BoxNode::Glyph(glyph) => {
                    let components = glyph
                        .ligature_components()
                        .unwrap_or(std::slice::from_ref(glyph));
                    for part in components {
                        if *font != (part.font, glyph.expansion) {
                            self.glyph_font(part.font, glyph.expansion)?;
                            self.write_char(' ')?;
                            *font = (part.font, glyph.expansion);
                        }
                        self.write_char(part.character)?;
                    }
                }
                BoxNode::Rule { .. } => self.write_char('|')?,
                BoxNode::Glue { spec, kind, .. } => {
                    if *spec != Glue::default() || !matches!(kind, GlueKind::Parameter(_)) {
                        self.write_char(' ')?;
                    }
                }
                BoxNode::MathBoundary { .. } if !node.is_text_direction() => {
                    self.write_char('$')?
                }
                BoxNode::Discretionary { pre, post, .. } => {
                    self.short_list(pre.iter(), font)?;
                    self.short_list(post.iter(), font)?;
                }
                BoxNode::Kern { .. } | BoxNode::Penalty { .. } => {}
                _ => self.write_str("[]")?,
            }
        }
        Ok(())
    }

    fn node(&mut self, node: &BoxNode) -> fmt::Result {
        match node {
            BoxNode::Glyph(glyph) => {
                self.glyph_font(glyph.font, glyph.expansion)?;
                write!(self, " {}", glyph.character)?;
                if let Some(components) = glyph.ligature_components() {
                    self.write_str(" (ligature ")?;
                    if glyph.left_boundary_hit {
                        self.write_char('|')?;
                    }
                    let mut font = glyph.font;
                    for component in components {
                        if component.font != font {
                            self.escaped(self.engine.font_identifier(component.font))?;
                            self.write_char(' ')?;
                            font = component.font;
                        }
                        self.write_char(component.character)?;
                    }
                    if glyph.right_boundary_hit {
                        self.write_char('|')?;
                    }
                    self.write_char(')')?;
                }
                Ok(())
            }
            BoxNode::Box { value, shift, .. } => self.box_value(value, *shift),
            BoxNode::Rule {
                width,
                height,
                depth,
                ..
            } => self.rule(*width, *height, *depth),
            BoxNode::Glue {
                kind: GlueKind::ConditionalMath,
                ..
            } => {
                self.escaped("glue(")?;
                self.escaped("nonscript)")
            }
            BoxNode::Glue {
                spec,
                kind: kind @ (GlueKind::Normal | GlueKind::Parameter(_)),
                ..
            } => {
                self.escaped("glue")?;
                if let GlueKind::Parameter(parameter) = kind {
                    self.write_char('(')?;
                    self.escaped(parameter.name())?;
                    self.write_char(')')?;
                }
                self.write_char(' ')?;
                self.glue(*spec, "")
            }
            BoxNode::Glue {
                spec,
                kind: GlueKind::Leaders(leaders),
                ..
            } => {
                self.escaped(match leaders.kind {
                    LeaderKind::Aligned => "leaders ",
                    LeaderKind::Centered => "cleaders ",
                    LeaderKind::Expanded => "xleaders ",
                })?;
                self.glue(*spec, "")?;
                self.nested('.', |display| {
                    if display.prefix.len() as i64 > display.depth {
                        return display.write_str(" []");
                    }
                    display.node_line()?;
                    match &leaders.body {
                        LeaderBody::Box(value) => display.box_value(value, 0),
                        LeaderBody::Rule {
                            width,
                            height,
                            depth,
                            ..
                        } => display.rule(*width, *height, *depth),
                    }
                })
            }
            BoxNode::Kern { width, kind, .. } => {
                self.escaped("kern")?;
                if matches!(kind, KernKind::Explicit | KernKind::Accent) {
                    self.write_char(' ')?;
                }
                self.write_str(&print_scaled(*width))?;
                match kind {
                    KernKind::Accent => self.write_str(" (for accent)"),
                    KernKind::LeftMargin => self.write_str(" (left margin)"),
                    KernKind::RightMargin => self.write_str(" (right margin)"),
                    KernKind::Normal | KernKind::Explicit => Ok(()),
                }
            }
            BoxNode::Penalty { value, .. } => {
                self.escaped("penalty ")?;
                write!(self, "{value}")
            }
            BoxNode::MathBoundary {
                direction: Some(direction),
                after,
                ..
            } => self.escaped(direction.marker(*after)),
            BoxNode::MathBoundary { width, after, .. } => {
                self.escaped(if *after { "mathoff" } else { "mathon" })?;
                if *width != 0 {
                    write!(self, ", surrounded {}", print_scaled(*width))?;
                }
                Ok(())
            }
            BoxNode::Discretionary {
                pre, post, replace, ..
            } => {
                self.escaped("discretionary")?;
                if !replace.is_empty() {
                    write!(self, " replacing {}", replace.len())?;
                }
                self.nested('.', |display| display.nodes(pre.iter()))?;
                self.nested('|', |display| display.nodes(post.iter()))
            }
            BoxNode::Language { value, .. } => {
                self.escaped("setlanguage")?;
                write!(
                    self,
                    "{} (hyphenmin {},{})",
                    value.language, value.left_min, value.right_min
                )
            }
            BoxNode::Mark { class, tokens, .. } => {
                self.escaped(if *class == 0 { "mark" } else { "marks" })?;
                if *class != 0 {
                    write!(self, "{class}")?;
                }
                self.tokens(tokens)
            }
            BoxNode::Adjustment { value, pre, .. } => {
                self.escaped(if *pre { "vadjust pre" } else { "vadjust" })?;
                self.nested('.', |display| display.nodes(value.nodes.iter()))
            }
            BoxNode::Insertion {
                class,
                value,
                split_top_skip,
                split_max_depth,
                float_cost,
                ..
            } => {
                self.escaped("insert")?;
                write!(
                    self,
                    "{class}, natural size {}; split(",
                    print_scaled(value.height + value.depth)
                )?;
                self.glue(*split_top_skip, "")?;
                write!(
                    self,
                    ",{}); float cost {float_cost}",
                    print_scaled(*split_max_depth)
                )?;
                self.nested('.', |display| display.nodes(value.nodes.iter()))
            }
            BoxNode::DeferredOutput(output) => match output {
                DeferredOutput::Open { index, name, .. } => {
                    self.escaped("openout")?;
                    write!(self, "{index}=")?;
                    for ch in self.engine.input_mode.characters(name) {
                        self.write_char(ch)?;
                    }
                    Ok(())
                }
                DeferredOutput::Write { index, tokens, .. } => {
                    self.escaped("write")?;
                    self.output_stream(source_output_stream(*index))?;
                    self.tokens(tokens)
                }
                DeferredOutput::Close { index, .. } => {
                    self.escaped("closeout")?;
                    self.output_stream(i64::from(*index))
                }
            },
            BoxNode::Special(special) => {
                self.escaped("special")?;
                let tokens = match &special.text {
                    SpecialText::Expanded(tokens) => tokens,
                    SpecialText::Shipout(tokens) => {
                        self.write_str(" shipout")?;
                        tokens
                    }
                };
                self.tokens(tokens)
            }
            BoxNode::Image { image, .. } => {
                self.escaped(if image.is_form() {
                    "pdfrefxform"
                } else {
                    "pdfrefximage"
                })?;
                write!(
                    self,
                    "({}+{})x{}",
                    print_scaled(image.height),
                    print_scaled(image.depth),
                    print_scaled(image.width)
                )
            }
            BoxNode::PdfObject { id, .. } => {
                self.escaped("pdfrefobj")?;
                let Some(body) = self.engine.pdf_object_tokens(*id) else {
                    self.write_char('{')?;
                    self.escaped("CLOBBERED.")?;
                    return self.write_char('}');
                };
                if let Some(attrs) = &body.stream {
                    if !attrs.is_empty() {
                        self.write_str(" attr")?;
                        self.tokens(attrs)?;
                    }
                    self.write_str(" stream")?;
                }
                if body.file {
                    self.write_str(" file")?;
                }
                self.tokens(&body.tokens)
            }
            BoxNode::PdfLink { operation, .. } => self.escaped(operation.command().name()),
            BoxNode::PdfSavePos { .. } => self.escaped("pdfsavepos"),
            BoxNode::PdfGraphics { operation, .. } => {
                use super::pdf_graphics::{PdfGraphicsOperand, color::Action};
                match operation {
                    PdfGraphicsOperand::Scanning => self.escaped("pdfgraphics"),
                    PdfGraphicsOperand::Direct(Ok(super::PdfGraphicsOperation::Literal(
                        literal,
                    ))) => {
                        self.escaped("pdfliteral")?;
                        self.write_str(literal.mode().suffix())?;
                        write!(self, "{{{}}}", literal.text())
                    }
                    PdfGraphicsOperand::ShipoutLiteral { mode, tokens } => {
                        self.escaped("pdfliteral shipout")?;
                        self.write_str(mode.suffix())?;
                        self.tokens(tokens)
                    }
                    PdfGraphicsOperand::Direct(Ok(
                        super::PdfGraphicsOperation::InterwordSpace(enabled),
                    )) => self.escaped(if *enabled {
                        "pdfinterwordspaceon"
                    } else {
                        "pdfinterwordspaceoff"
                    }),
                    PdfGraphicsOperand::Direct(Ok(super::PdfGraphicsOperation::FakeSpace)) => {
                        self.escaped("pdffakespace")
                    }
                    PdfGraphicsOperand::Direct(operation) => {
                        self.escaped("pdfgraphics ")?;
                        write!(self, "{operation:?}")
                    }
                    PdfGraphicsOperand::Color(node) => {
                        self.escaped("pdfcolorstack ")?;
                        write!(self, "{} ", node.stack)?;
                        match &node.action {
                            Action::Set(tokens) => {
                                self.write_str("set ")?;
                                self.tokens(tokens)
                            }
                            Action::Push(tokens) => {
                                self.write_str("push ")?;
                                self.tokens(tokens)
                            }
                            Action::Pop => self.write_str("pop"),
                            Action::Current => self.write_str("current"),
                        }
                    }
                }
            }
        }
    }

    fn rule(&mut self, width: Option<i64>, height: Option<i64>, depth: Option<i64>) -> fmt::Result {
        let dimension = |value: Option<i64>| value.map_or_else(|| "*".to_owned(), print_scaled);
        self.escaped("rule")?;
        write!(
            self,
            "({}+{})x{}",
            dimension(height),
            dimension(depth),
            dimension(width)
        )
    }

    fn box_value(&mut self, value: &TexBox, shift: i64) -> fmt::Result {
        self.box_value_nodes(value, shift, value.nodes.iter())
    }

    fn box_value_nodes<'a>(
        &mut self,
        value: &TexBox,
        shift: i64,
        nodes: impl Iterator<Item = &'a BoxNode>,
    ) -> fmt::Result {
        self.escaped(if value.unresolved_alignment {
            "unsetbox"
        } else if value.kind == BoxKind::Horizontal {
            "hbox"
        } else {
            "vbox"
        })?;
        write!(
            self,
            "({}+{})x{}",
            print_scaled(value.height),
            print_scaled(value.depth),
            print_scaled(value.width)
        )?;
        let glue = value.glue_set;
        if glue.sign != GlueSign::Normal && glue.numerator != 0 && glue.denominator != 0 {
            self.write_str(", glue set ")?;
            if glue.sign == GlueSign::Shrink {
                self.write_str("- ")?;
            }
            let ratio = glue.numerator as f64 / glue.denominator as f64;
            if ratio > 20_000.0 {
                self.write_char('>')?;
            } else if ratio < -20_000.0 {
                self.write_str("< -")?;
            }
            let ratio = if ratio < -20_000.0 {
                20_000.0
            } else {
                ratio.min(20_000.0)
            };
            write!(
                self,
                "{}{}",
                print_scaled((ratio * 65_536.0).round() as i64),
                flex_unit(glue.order, "")
            )?;
        }
        if shift != 0 {
            write!(self, ", shifted {}", print_scaled(shift))?;
        }
        if value.is_display() && self.engine.code_limits() != super::TexCodeLimits::Tex82 {
            self.write_str(", display")?;
        }
        self.nested('.', |display| display.nodes(nodes))
    }

    fn glue(&mut self, spec: Glue, unit: &str) -> fmt::Result {
        write!(self, "{}{unit}", print_scaled(spec.width))?;
        for (word, flex) in [("plus", spec.stretch), ("minus", spec.shrink)] {
            if flex.amount != 0 {
                write!(
                    self,
                    " {word} {}{}",
                    print_scaled(flex.amount),
                    flex_unit(flex.order, unit)
                )?;
            }
        }
        Ok(())
    }

    fn output_stream(&mut self, index: i64) -> fmt::Result {
        match index {
            0..=15 => write!(self, "{index}"),
            16 => self.write_char('*'),
            _ => self.write_char('-'),
        }
    }

    fn tokens(&mut self, tokens: &[TexToken]) -> fmt::Result {
        self.write_char('{')?;
        let mut remaining = self.engine.max_print_line();
        for token in tokens {
            let text = self.engine.converted_token(token.kind, true, true);
            if text.len() > remaining {
                self.escaped("ETC.")?;
                break;
            }
            self.write_str(&text)?;
            remaining -= text.len();
        }
        self.write_char('}')
    }
}

fn flex_unit(order: u8, unit: &str) -> &str {
    match order {
        0 => unit,
        1 => "fil",
        2 => "fill",
        _ => "filll",
    }
}
