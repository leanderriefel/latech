//! e-TeX group and conditional diagnostics. Retain the evaluated opener, since
//! aliases, assignments and suspended semantic nests can change before a show.
use super::boxes::{BoxContext, BoxKind, DiscretionaryPart, Packing};
use super::diagnostics::MAX_DIAGNOSTIC_BYTES;
use super::dimensions::print_scaled;
use super::leaders::LeaderKind;
use super::primitives::Command;
use super::{Group, GroupKind, Primitive, TexEngine, parameters};
use crate::{CompileError, Origin};
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum GroupEntry {
    Brace,
    Frontend,
    Explicit,
    Output,
    Box {
        kind: BoxKind,
        context: BoxContext,
        packing: Packing,
        adjusted: bool,
    },
    Alignment {
        vertical: bool,
        packing: Packing,
    },
    AlignRow,
    AlignEntry,
    NoAlign,
    Discretionary(DiscretionaryPart),
    Insert {
        pre: bool,
    },
    Vcenter(Packing),
    MathChoice(u8),
    MathGroup,
    InlineMath,
    DisplayMath,
    Equation {
        left: bool,
    },
    MathLeft {
        middle: bool,
    },
}

impl GroupEntry {
    pub(super) fn kind(self) -> GroupKind {
        self.classification().0
    }

    pub(super) fn name(self) -> &'static str {
        self.classification().2
    }

    pub(super) fn source_type(self) -> u8 {
        self.classification().1
    }

    // The closing token and e-TeX group type differ for constructed boxes.
    fn classification(self) -> (GroupKind, u8, &'static str) {
        use GroupKind as Close;
        match self {
            Self::Brace => (Close::Brace, 1, "simple"),
            Self::Frontend => (Close::Frontend, 1, "simple"),
            Self::Box { kind, adjusted, .. } => match kind {
                BoxKind::Horizontal if adjusted => (Close::Brace, 3, "adjusted hbox"),
                BoxKind::Horizontal => (Close::Brace, 2, "hbox"),
                BoxKind::Vertical => (Close::Brace, 4, "vbox"),
                BoxKind::Top => (Close::Brace, 5, "vtop"),
            },
            Self::Alignment { .. } | Self::AlignRow | Self::AlignEntry => {
                (Close::Alignment, 6, "align")
            }
            Self::NoAlign => (Close::NoAlign, 7, "no align"),
            Self::Output => (Close::Output, 8, "output"),
            Self::MathGroup => (Close::MathGroup, 9, "math"),
            Self::Discretionary(_) => (Close::Brace, 10, "disc"),
            Self::Insert { .. } => (Close::Insert, 11, "insert"),
            Self::Vcenter(_) => (Close::Brace, 12, "vcenter"),
            Self::MathChoice(_) => (Close::MathChoice, 13, "math choice"),
            Self::Explicit => (Close::Explicit, 14, "semi simple"),
            Self::InlineMath | Self::DisplayMath | Self::Equation { .. } => {
                (Close::MathShift, 15, "math shift")
            }
            Self::MathLeft { .. } => (Close::MathLeft, 16, "math left"),
        }
    }

    fn opener(self, escape: &str) -> String {
        match self {
            Self::Brace | Self::Frontend | Self::MathGroup => "{".into(),
            Self::Explicit => format!("{escape}begingroup"),
            Self::Output => format!("{escape}output"),
            Self::Box {
                kind,
                packing,
                context,
                ..
            } => {
                let name = match kind {
                    BoxKind::Horizontal => "hbox",
                    BoxKind::Vertical => "vbox",
                    BoxKind::Top => "vtop",
                };
                format!(
                    "{}{escape}{name}{}{{",
                    context.prefix(escape),
                    specification(packing)
                )
            }
            Self::Alignment { vertical, packing } => {
                let name = if vertical { "valign" } else { "halign" };
                format!("{escape}{name}{}{{", specification(packing))
            }
            Self::AlignRow => format!("{escape}cr"),
            Self::AlignEntry => "align entry".into(),
            Self::NoAlign => format!("{escape}noalign{{"),
            Self::Discretionary(part) => {
                let previous = match part {
                    DiscretionaryPart::Pre => "",
                    DiscretionaryPart::Post => "{}",
                    DiscretionaryPart::Replace => "{}{}",
                };
                format!("{escape}discretionary{previous}{{")
            }
            // TeX Live's pdfTeX reports the pre-adjust flag from the save stack.
            Self::Insert { pre } => format!("{escape}insert{}{{", u8::from(pre)),
            Self::Vcenter(packing) => format!("{escape}vcenter{}{{", specification(packing)),
            Self::MathChoice(branch) => {
                format!("{escape}mathchoice{}{{", "{}".repeat(branch.into()))
            }
            Self::InlineMath => "$".into(),
            Self::DisplayMath => "$$".into(),
            Self::Equation { left } => format!("{escape}{}", if left { "leqno" } else { "eqno" }),
            Self::MathLeft { middle } => {
                format!("{escape}{}", if middle { "middle" } else { "left" })
            }
        }
    }
}

fn specification(packing: Packing) -> String {
    match packing {
        Packing::Natural | Packing::Spread(0) | Packing::To(0) => String::new(),
        Packing::To(size) => format!(" to{}pt", print_scaled(size)),
        Packing::Spread(size) => format!(" spread{}pt", print_scaled(size)),
    }
}

impl BoxContext {
    fn prefix(self, escape: &str) -> String {
        match self {
            Self::Append | Self::Shift { amount: 0, .. } => String::new(),
            Self::Shipout => format!("{escape}shipout"),
            Self::Set { index, global } => {
                let prefix = if global {
                    format!("{escape}global")
                } else {
                    String::new()
                };
                format!("{prefix}{escape}setbox{index}=")
            }
            Self::Leaders(kind) => {
                let name = match kind {
                    LeaderKind::Aligned => "leaders",
                    LeaderKind::Centered => "cleaders",
                    LeaderKind::Expanded => "xleaders",
                };
                format!("{escape}{name}")
            }
            Self::Shift { horizontal, amount } => {
                let name = match (horizontal, amount < 0) {
                    (true, true) => "raise",
                    (true, false) => "lower",
                    (false, true) => "moveleft",
                    (false, false) => "moveright",
                };
                format!("{escape}{name}{}pt", print_scaled(amount.abs()))
            }
        }
    }
}

pub(super) enum GroupTrace {
    Enter,
    Leave,
}

impl TexEngine<'_> {
    pub(super) fn trace_group(
        &mut self,
        group: &Group,
        event: GroupTrace,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let name = group.entry.name();
        let line = self.line_at_checkpoint(group.start);
        let level = self.group_depth() + 1;
        let (action, location) = match event {
            GroupTrace::Enter => ("entering", "at"),
            GroupTrace::Leave => ("leaving", "entered at"),
        };
        self.report_traced_diagnostic(
            format!("{{{action} {name} group (level {level}) {location} line {line}}}"),
            false,
            origin,
        )
    }

    pub(super) fn group_stack(&self, origin: Origin) -> Result<String, CompileError> {
        let mut body = String::new();
        let escape = self.escape_prefix();
        let too_large = || {
            self.source_map
                .error(origin, "TeX stack diagnostic exceeds 1 MiB")
        };
        if self.groups.len() > MAX_DIAGNOSTIC_BYTES / 32 {
            return Err(too_large());
        }
        let lines = self.stack_lines(self.groups.iter().map(|group| group.start));
        for (index, (group, line)) in self.groups.iter().zip(lines).enumerate().rev() {
            let name = group.entry.name();
            let opener = group.entry.opener(&escape);
            write!(
                body,
                "\n### {name} group (level {}) entered at line {line} ({opener})",
                index + 1
            )
            .unwrap();
            if body.len() > MAX_DIAGNOSTIC_BYTES {
                return Err(too_large());
            }
        }
        body.push_str("\n### bottom level");
        Ok(body)
    }

    #[inline]
    pub(super) fn trace_conditional(
        &mut self,
        command: Primitive,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.count_value(parameters::TRACING_IFS) <= 0 {
            return Ok(());
        }
        self.trace_conditional_slow(command, origin)
    }

    #[cold]
    #[inline(never)]
    fn trace_conditional_slow(
        &mut self,
        command: Primitive,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let mut body = self.command_trace_opening();
        let delimiter = match command {
            Primitive::Or => Some("or"),
            Primitive::Else => Some("else"),
            Primitive::Fi => Some("fi"),
            _ => None,
        };
        if let Some(name) = delimiter {
            write!(body, "{}{name}: ", self.escape_prefix()).unwrap();
        }
        let level = self.conditionals.len();
        if let Some(test) = self.conditionals.last() {
            let name = self.conditional_label(test, origin)?;
            let start = self.resolve_trace_line(test.start);
            self.conditionals[level - 1].start = start;
            let line = self.line_at_checkpoint(start);
            let colon = if delimiter.is_some() { "" } else { ":" };
            write!(body, "{name}{colon} (level {level}) entered on line {line}").unwrap();
        } else {
            write!(body, "{}if (level 0)", self.escape_prefix()).unwrap();
        }
        body.push('}');
        self.report_traced_diagnostic(body, false, origin)
    }

    fn conditional_stack(&self, origin: Origin) -> Result<String, CompileError> {
        let mut body = String::new();
        let escape = self.escape_prefix();
        let too_large = || {
            self.source_map
                .error(origin, "TeX stack diagnostic exceeds 1 MiB")
        };
        if self.conditionals.is_empty() {
            body.push_str("\n### no active conditionals");
        }
        let lines = self.stack_lines(self.conditionals.iter().map(|test| test.start));
        for (index, (test, line)) in self.conditionals.iter().zip(lines).enumerate().rev() {
            let name = self.conditional_label(test, origin)?;
            write!(body, "\n### level {}: {name}", index + 1).unwrap();
            if test.in_else {
                write!(body, "{escape}else").unwrap();
            }
            write!(body, " entered on line {line}").unwrap();
            if body.len() > MAX_DIAGNOSTIC_BYTES {
                return Err(too_large());
            }
        }
        Ok(body)
    }

    pub(super) fn execute_stack_show(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let body = match command {
            Command::Showifs => self.conditional_stack(origin)?,
            Command::Showgroups => self.group_stack(origin)?,
            _ => unreachable!("stack diagnostic"),
        };
        self.report_list_show(body, origin)
    }
}
