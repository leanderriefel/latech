use super::super::{Failure, Location, ScanResult, horizontal_space};

const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const MIN_BREAK: usize = 3;
const MAX_LINE: usize = 79;

#[derive(Default)]
pub(super) struct Output {
    pub(super) bytes: Vec<u8>,
    line: Vec<u8>,
}

impl Output {
    pub(super) fn write(&mut self, text: &[u8], location: &Location) -> ScanResult<()> {
        let before = self.line.len();
        if text.len() > MAX_LINE_BYTES - before {
            return Err(Failure::limit(
                location.clone(),
                "BST pending output line exceeds 4 MiB",
            ));
        }
        self.line.extend_from_slice(text);
        let mut start = 0;
        let mut indent = 0;
        while self.line.len() - start + indent > MAX_LINE {
            let tail = &self.line[start..];
            let maximum = MAX_LINE - indent;
            let minimum = MIN_BREAK - indent;
            let backward = (minimum..=maximum)
                .rev()
                .find(|&at| horizontal_space(tail[at]));
            let split = backward.or_else(|| {
                // A previous write already searched the unbroken prefix.
                let first = if start == 0 {
                    before.max(maximum + 1)
                } else {
                    maximum + 1
                };
                let begin = first
                    + tail[first..]
                        .iter()
                        .position(|&byte| horizontal_space(byte))?;
                let count = tail[begin..]
                    .iter()
                    .take_while(|&&byte| horizontal_space(byte))
                    .count();
                Some(begin + count - 1)
            });
            let Some(split) = split else {
                break;
            };
            Self::emit(&mut self.bytes, &tail[..split], indent, location)?;
            start += split + 1;
            indent = 2;
        }
        if start != 0 {
            self.line.copy_within(start.., indent);
            self.line.truncate(self.line.len() - start + indent);
            self.line[..indent].fill(b' ');
        }
        Ok(())
    }

    pub(super) fn newline(&mut self, location: &Location) -> ScanResult<()> {
        Self::emit(&mut self.bytes, &self.line, 0, location)?;
        self.line.clear();
        Ok(())
    }

    fn emit(
        bytes: &mut Vec<u8>,
        line: &[u8],
        indent: usize,
        location: &Location,
    ) -> ScanResult<()> {
        let content = match line.iter().rposition(|&byte| !horizontal_space(byte)) {
            Some(last) => &line[..=last],
            None if line.is_empty() && indent == 0 => b"",
            None => return Ok(()),
        };
        if content.len() + indent + 1 > MAX_OUTPUT_BYTES - bytes.len() {
            return Err(Failure::limit(
                location.clone(),
                "BST output exceeds 64 MiB",
            ));
        }
        bytes.extend_from_slice(&b"  "[..indent]);
        bytes.extend_from_slice(content);
        bytes.push(b'\n');
        Ok(())
    }
}
