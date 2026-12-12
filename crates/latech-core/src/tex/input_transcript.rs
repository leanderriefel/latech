//! File boundaries for the ordered source execution transcript.

use super::diagnostics::{MAX_DIAGNOSTIC_BYTES, diagnostic_character};
use super::{InputFrame, TexEngine};
use crate::{CompileError, Origin};
use std::path::Path;

pub(super) const LINE_WIDTH: usize = 79;

pub(super) enum Boundary<'a> {
    Open(&'a str),
    Close,
    EndJob,
}

impl<'a> Boundary<'a> {
    pub(super) fn parts(&self, column: usize) -> (&'static str, &'a str) {
        match self {
            Self::Open(name) if column != 0 => (" (", name),
            Self::Open(name) => ("(", name),
            Self::Close => (")", ""),
            Self::EndJob => (" )", ""),
        }
    }

    pub(super) fn write_line(&self, text: &mut String) {
        let (punctuation, name) = self.parts(0);
        for (index, ch) in punctuation.chars().chain(name.chars()).enumerate() {
            if index != 0 && index % LINE_WIDTH == 0 {
                text.push('\n');
            }
            text.push(ch);
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn trace_input_open(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.runtime.native_bootstrap {
            return Ok(());
        }
        let source = &self.source_map.sources[self.source_index];
        if source.path.len() > MAX_DIAGNOSTIC_BYTES / 4 {
            return Err(self
                .source_map
                .error(origin, "TeX input filename exceeds the transcript limit"));
        }
        let input = printed_path(Path::new(&source.path));
        let main_path = self
            .source_map
            .main_source()
            .map(|main| printed_path(Path::new(&main.path)));
        let location = main_path
            .as_deref()
            .and_then(|main| Path::new(main).parent())
            .and_then(|directory| Path::new(&input).strip_prefix(directory).ok())
            .filter(|relative| !relative.as_os_str().is_empty() && relative.is_relative());
        let name = match location {
            Some(relative) => format!("./{}", relative.display()),
            None => input,
        };
        let name: String = name
            .chars()
            .flat_map(|ch| {
                let (encoded, count) = diagnostic_character(ch, ch.is_control());
                encoded.into_iter().take(count)
            })
            .collect();
        self.queue_input_boundary(origin, Boundary::Open(&name))
    }

    pub(super) fn trace_input_eof(&mut self) -> Result<(), CompileError> {
        if self
            .pseudo_input
            .as_ref()
            .map_or(!self.runtime.native_bootstrap, |input| input.traced)
        {
            let origin = self.source_map.sources[self.source_index]
                .included_from
                .expect("nested input frame has an origin");
            if self.pseudo_input.is_some() {
                self.charge_printed_diagnostic(1, origin)?;
            }
            self.queue_input_boundary(origin, Boundary::Close)?;
        }
        Ok(())
    }

    pub(super) fn trace_input_end_job(&mut self) -> Result<(), CompileError> {
        let current = (self.source_index, self.pseudo_input.as_deref());
        let parents = self.frames.iter().rev().filter_map(|frame| match frame {
            InputFrame::File {
                source_index,
                pseudo_input,
                ..
            } => Some((*source_index, pseudo_input.as_deref())),
            _ => None,
        });
        let origins: Vec<_> = std::iter::once(current)
            .chain(parents)
            .filter(|(_, pseudo)| {
                pseudo.map_or(!self.runtime.native_bootstrap, |input| input.traced)
            })
            .filter_map(|(index, pseudo)| {
                self.source_map.sources[index]
                    .included_from
                    .map(|origin| (origin, pseudo.is_some()))
            })
            .collect();
        for (origin, pseudo) in origins {
            if pseudo {
                self.charge_printed_diagnostic(2, origin)?;
            }
            self.queue_input_boundary(origin, Boundary::EndJob)?;
        }
        Ok(())
    }
}

fn printed_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        let path = path.replace('\\', "/");
        if let Some(unc) = path.strip_prefix("//?/UNC/") {
            return format!("//{unc}");
        }
        return path.strip_prefix("//?/").unwrap_or(&path).to_owned();
    }
    path.into_owned()
}
