use std::{
    collections::{HashMap, HashSet},
    io,
};

use super::{
    Diagnostics, Failure, InputBudget, InputFile, JobLog, Location, MAX_CITATIONS, Outcome,
    Reference, ScanResult, Severity, horizontal_space, show,
};

const MAX_AUX_DEPTH: usize = 20;

#[derive(Debug)]
pub struct AuxPlan {
    citations: Vec<Reference>,
    wildcard_at: Option<usize>,
    databases: Vec<Reference>,
    style: Reference,
    pub(super) input_budget: InputBudget,
}

impl AuxPlan {
    pub fn citations(&self) -> &[Reference] {
        &self.citations
    }

    /// The number of explicit citations before the first wildcard.
    pub fn wildcard_at(&self) -> Option<usize> {
        self.wildcard_at
    }

    /// Database names appear here as written in the AUX.
    pub fn databases(&self) -> &[Reference] {
        &self.databases
    }

    /// The style name appears here as written in the AUX.
    pub fn style(&self) -> &Reference {
        &self.style
    }
}

/// Read the main AUX and visit each included AUX at its position in that file.
/// The resolver receives the name as written and the maximum permitted bytes.
pub fn read_aux(
    main: InputFile,
    include: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
) -> Outcome<AuxPlan> {
    read_aux_recorded(main, include, None)
}

pub(super) fn read_aux_recorded(
    main: InputFile,
    mut include: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    log: Option<&mut JobLog>,
) -> Outcome<AuxPlan> {
    let budget = match InputBudget::main(&main) {
        Ok(budget) => budget,
        Err(failure) => {
            let mut diagnostics = Diagnostics::new(log);
            failure.report(&mut diagnostics);
            return diagnostics.finish(None);
        }
    };
    let mut reader = AuxReader {
        diagnostics: Diagnostics::new(log),
        budget,
        included: HashSet::from([main.path.as_os_str().as_encoded_bytes().to_vec()]),
        citation_indices: HashMap::new(),
        citations: Vec::new(),
        wildcard_at: None,
        citation_seen: false,
        databases: None,
        style: Style::Missing,
    };
    let plan = match reader.scan(&main, 1, &mut include) {
        Ok(()) => reader.finish(main.location(0, 0)),
        Err(failure) => {
            failure.report(&mut reader.diagnostics);
            None
        }
    };
    reader.diagnostics.finish(plan)
}

struct AuxReader<'a> {
    diagnostics: Diagnostics<'a>,
    budget: InputBudget,
    included: HashSet<Vec<u8>>,
    citation_indices: HashMap<Vec<u8>, usize>,
    citations: Vec<Reference>,
    wildcard_at: Option<usize>,
    citation_seen: bool,
    databases: Option<Vec<Reference>>,
    style: Style,
}

enum Style {
    Missing,
    Invalid,
    Found(Reference),
}

impl AuxReader<'_> {
    fn scan(
        &mut self,
        file: &InputFile,
        depth: usize,
        include: &mut impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    ) -> ScanResult<()> {
        let mut offset = 0;
        let mut line_number = 0;
        for line in file
            .bytes
            .split_inclusive(|&byte| matches!(byte, b'\r' | b'\n'))
        {
            let physical_len = line.len();
            if line == b"\n" && offset > 0 && file.bytes[offset - 1] == b'\r' {
                offset += 1;
                continue;
            }
            line_number += 1;
            let len = line
                .iter()
                .rposition(|&byte| !horizontal_space(byte) && !matches!(byte, b'\r' | b'\n'))
                .map_or(0, |index| index + 1);
            let line = &line[..len];
            if let Some(open) = line.iter().position(|&byte| byte == b'{') {
                let command = file.location(offset, offset + open);
                let mut arguments = Arguments {
                    file,
                    payload: &line[open + 1..],
                    start: offset + open + 1,
                    finished: false,
                };
                if let Err(failure) =
                    self.command(&line[..open], command, &mut arguments, depth, include)
                {
                    if failure.stops_job() {
                        return Err(failure);
                    }
                    failure.report_with(&mut self.diagnostics, |log, item, classic| {
                        log.source_error(
                            classic.unwrap_or(&item.message).as_bytes(),
                            file.name(),
                            line_number,
                            line,
                            item.location.span.start.saturating_sub(offset),
                            b"command",
                        );
                    });
                }
            }
            if self.diagnostics.exceeded() {
                break;
            }
            offset += physical_len;
        }
        Ok(())
    }

    fn command(
        &mut self,
        name: &[u8],
        location: Location,
        args: &mut Arguments<'_>,
        depth: usize,
        include: &mut impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    ) -> ScanResult<()> {
        match name {
            br"\citation" => {
                self.citation_seen = true;
                while let Some(reference) = args.next(true)? {
                    self.cite(reference)?;
                }
            }
            br"\bibdata" => {
                if self.databases.is_some() {
                    return Err(Failure::syntax(
                        location,
                        "duplicate bibliography database command",
                    ));
                }
                let mut names = HashSet::new();
                let databases = self.databases.insert(Vec::new());
                while let Some(reference) = args.next(true)? {
                    if !names.insert(reference.name.clone()) {
                        return Err(Failure::syntax(
                            reference.location,
                            format!(
                                "duplicate bibliography database {:?}",
                                show(&reference.name)
                            ),
                        ));
                    }
                    if databases.len() == super::MAX_INPUT_FILES {
                        return Err(Failure::limit(
                            reference.location,
                            "bibliography database file limit exceeded",
                        ));
                    }
                    databases.push(reference);
                }
            }
            br"\bibstyle" => {
                if !matches!(self.style, Style::Missing) {
                    return Err(Failure::syntax(
                        location,
                        "duplicate bibliography style command",
                    ));
                }
                self.style = Style::Invalid;
                if let Some(style) = args.next(false)? {
                    if let Some(log) = self.diagnostics.log.as_deref_mut() {
                        log.mark_style();
                    }
                    self.style = Style::Found(style);
                }
            }
            br"\@input" => {
                let Some(reference) = args.next(false)? else {
                    return Ok(());
                };
                if !reference.name.ends_with(b".aux") {
                    return Err(Failure::syntax(
                        reference.location,
                        "included bibliography file must end in .aux",
                    ));
                }
                if depth == MAX_AUX_DEPTH {
                    return Err(Failure::limit(
                        reference.location,
                        "bibliography AUX include depth exceeded",
                    ));
                }
                if !self.included.insert(reference.name.clone()) {
                    return Err(Failure::syntax(
                        reference.location,
                        format!("duplicate AUX input {:?}", show(&reference.name)),
                    ));
                }
                let child = self.budget.load(&reference, "AUX input", include)?;
                if let Some(log) = self.diagnostics.log.as_deref_mut() {
                    let level = depth.to_string();
                    log.line(&[
                        b"A level-",
                        level.as_bytes(),
                        b" auxiliary file: ",
                        child.name(),
                    ]);
                }
                self.scan(&child, depth + 1, include)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn cite(&mut self, reference: Reference) -> ScanResult<()> {
        if reference.name == b"*" {
            if self.wildcard_at.is_some() {
                return Err(Failure::syntax(
                    reference.location,
                    "duplicate bibliography wildcard",
                ));
            }
            self.wildcard_at = Some(self.citations.len());
            return Ok(());
        }
        let folded = reference.name.to_ascii_lowercase();
        if let Some(&index) = self.citation_indices.get(&folded) {
            let first = &self.citations[index].name;
            if first != &reference.name {
                return Err(Failure::syntax(
                    reference.location,
                    format!(
                        "case mismatch between citation keys {:?} and {:?}",
                        show(&reference.name),
                        show(first)
                    ),
                ));
            }
            return Ok(());
        }
        if self.citations.len() == MAX_CITATIONS {
            return Err(Failure::limit(
                reference.location,
                "bibliography citation limit exceeded",
            ));
        }
        self.citation_indices.insert(folded, self.citations.len());
        self.citations.push(reference);
        Ok(())
    }

    fn finish(&mut self, root: Location) -> Option<AuxPlan> {
        let mut missing = false;
        let citation_error = if !self.citation_seen {
            Some("missing bibliography citation command")
        } else if self.citations.is_empty() && self.wildcard_at.is_none() {
            Some("missing bibliography citation keys")
        } else {
            None
        };
        let database_error = match self.databases.as_deref() {
            None => Some("missing bibliography database command"),
            Some([]) => Some("missing bibliography database names"),
            Some(_) => None,
        };
        let style_error = match self.style {
            Style::Missing => Some("missing bibliography style command"),
            Style::Invalid => Some("invalid bibliography style command"),
            Style::Found(_) => None,
        };
        for error in [citation_error, database_error, style_error]
            .into_iter()
            .flatten()
        {
            self.diagnostics.push(Severity::Error, root.clone(), error);
            missing = true;
        }
        if missing {
            return None;
        }
        let Style::Found(style) = std::mem::replace(&mut self.style, Style::Missing) else {
            return None;
        };
        Some(AuxPlan {
            citations: std::mem::take(&mut self.citations),
            wildcard_at: self.wildcard_at,
            databases: self.databases.take()?,
            style,
            input_budget: self.budget,
        })
    }
}

struct Arguments<'a> {
    file: &'a InputFile,
    payload: &'a [u8],
    start: usize,
    finished: bool,
}

impl Arguments<'_> {
    fn next(&mut self, list: bool) -> ScanResult<Option<Reference>> {
        if self.finished {
            return Ok(None);
        }
        let Some(end) = self
            .payload
            .iter()
            .position(|&byte| byte == b'}' || (list && byte == b',') || horizontal_space(byte))
        else {
            return Err(Failure::syntax(
                self.file
                    .location(self.start, self.start + self.payload.len()),
                "missing closing brace in AUX command",
            ));
        };
        let delimiter = self.payload[end];
        let reference = Reference {
            name: self.payload[..end].to_vec(),
            location: self.file.location(self.start, self.start + end),
        };
        let delimiter_span = self.file.location(self.start + end, self.start + end + 1);
        if horizontal_space(delimiter) {
            return Err(
                Failure::syntax(delimiter_span, "white space in AUX argument")
                    .classic("White space in argument"),
            );
        }
        if delimiter == b'}' {
            if self.payload.len() != end + 1 {
                return Err(Failure::syntax(
                    self.file
                        .location(self.start + end + 1, self.start + self.payload.len()),
                    "unexpected bytes after AUX command",
                ));
            }
            self.finished = true;
            Ok(Some(reference))
        } else {
            self.start += end + 1;
            self.payload = &self.payload[end + 1..];
            Ok(Some(reference))
        }
    }
}
