use super::Severity;

const MAX_LOG_BODY_BYTES: usize = 2 * 1024 * 1024 - 256;
const MAX_CONTEXT_BYTES: usize = 256;

pub(super) const LOG_LIMIT_MESSAGE: &str = "bibliography job log exceeded its size limit";

pub(super) struct JobLog {
    bytes: Vec<u8>,
    style_at: Option<usize>,
    truncated: bool,
    stopped: bool,
}

impl JobLog {
    pub(super) fn new(main: &[u8]) -> Self {
        let mut log = Self {
            bytes: Vec::new(),
            style_at: None,
            truncated: false,
            stopped: false,
        };
        log.line(&[b"This is Latech BibTeX (native)"]);
        log.line(&[b"The top-level auxiliary file: ", main]);
        log
    }

    pub(super) fn line(&mut self, parts: &[&[u8]]) {
        let bytes = parts.iter().map(|part| part.len()).sum::<usize>() + 1;
        if !self.reserve_record(bytes) {
            return;
        }
        for part in parts {
            self.bytes.extend_from_slice(part);
        }
        self.bytes.push(b'\n');
    }

    pub(super) fn diagnostic(&mut self, severity: Severity, message: &[u8]) {
        match severity {
            Severity::Warning => self.line(&[b"Warning--", message]),
            Severity::Error => self.line(&[message]),
        }
    }

    pub(super) fn mark_style(&mut self) {
        self.style_at = Some(self.bytes.len());
    }

    pub(super) fn style(&mut self, prefix: &[u8], name: &[u8]) {
        let Some(at) = self.style_at.take() else {
            self.line(&[prefix, name]);
            return;
        };
        if !self.reserve_record(prefix.len() + name.len() + 1) {
            return;
        }
        let line = prefix.iter().chain(name).copied().chain([b'\n']);
        self.bytes.splice(at..at, line);
    }

    pub(super) fn source_error(
        &mut self,
        message: &[u8],
        name: &[u8],
        line_number: usize,
        line: &[u8],
        column: usize,
        record_kind: &[u8],
    ) {
        let number = line_number.to_string();
        self.line(&[message, b"---line ", number.as_bytes(), b" of file ", name]);
        let column = column.min(line.len());
        let start = column.saturating_sub(MAX_CONTEXT_BYTES / 2);
        let end = line.len().min(column + MAX_CONTEXT_BYTES / 2);
        let visible = line[start..end]
            .iter()
            .map(|byte| if *byte == b'\t' { b' ' } else { *byte })
            .collect::<Vec<_>>();
        let split = column - start;
        self.line(&[b" : ", &visible[..split]]);
        self.line(&[
            b" : ",
            &[b' '; MAX_CONTEXT_BYTES / 2][..split],
            &visible[split..],
        ]);
        if line[..column]
            .iter()
            .all(|&byte| matches!(byte, b' ' | b'\t'))
        {
            self.line(&[b"(Error may have been on previous line)"]);
        }
        self.line(&[b"I'm skipping whatever remains of this ", record_kind]);
    }

    pub(super) fn source_warning(
        &mut self,
        [prefix, subject, suffix]: [&[u8]; 3],
        name: &[u8],
        line_number: usize,
    ) {
        self.line(&[b"Warning--", prefix, subject, suffix]);
        let number = line_number.to_string();
        self.line(&[b"--line ", number.as_bytes(), b" of file ", name]);
    }

    pub(super) fn stop(&mut self) {
        self.stopped = true;
    }

    pub(super) fn stopped(&self) -> bool {
        self.stopped
    }

    pub(super) fn truncated(&self) -> bool {
        self.truncated
    }

    pub(super) fn finish(mut self, errors: usize, warnings: usize) -> Vec<u8> {
        if self.truncated {
            self.bytes.extend_from_slice(b"Latech: ");
            self.bytes.extend_from_slice(LOG_LIMIT_MESSAGE.as_bytes());
            self.bytes.push(b'\n');
        }
        let summary = match (errors, warnings) {
            (1, _) => "(There was 1 error message)\n".to_owned(),
            (2.., _) => format!("(There were {errors} error messages)\n"),
            (0, 1) => "(There was 1 warning)\n".to_owned(),
            (0, 2..) => format!("(There were {warnings} warnings)\n"),
            _ => String::new(),
        };
        self.bytes.extend_from_slice(summary.as_bytes());
        self.bytes
    }

    fn reserve_record(&mut self, bytes: usize) -> bool {
        if bytes > MAX_LOG_BODY_BYTES - self.bytes.len() {
            self.truncated = true;
        }
        !self.truncated
    }
}

pub(super) struct SourceLines<'a> {
    bytes: &'a [u8],
    start: usize,
    end: usize,
    number: usize,
    trim: Option<usize>,
}

impl<'a> SourceLines<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            start: 0,
            end: line_end(bytes, 0),
            number: 1,
            trim: None,
        }
    }

    // Reported tokens advance in source order. Keep the current line so
    // repeated diagnostics do not rescan the preceding input.
    pub(super) fn at(&mut self, offset: usize) -> (usize, &'a [u8], usize) {
        while offset > self.end && self.end < self.bytes.len() {
            self.start = self.end
                + if self.bytes[self.end..].starts_with(b"\r\n") {
                    2
                } else {
                    1
                };
            self.end = line_end(self.bytes, self.start);
            self.number += 1;
            self.trim = None;
        }
        let line = &self.bytes[self.start..self.end];
        let length = *self.trim.get_or_insert_with(|| {
            line.iter()
                .rposition(|&byte| !matches!(byte, b' ' | b'\t'))
                .map_or(0, |index| index + 1)
        });
        (
            self.number,
            &line[..length],
            offset.saturating_sub(self.start),
        )
    }
}

fn line_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|&byte| matches!(byte, b'\r' | b'\n'))
        .map_or(bytes.len(), |offset| start + offset)
}
