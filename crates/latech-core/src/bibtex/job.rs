use std::{ffi::OsStr, io};

use super::{
    Diagnostic, InputFile, JobLog, Kind, MAX_INPUT_BYTES, Reference, Severity, StyleOutput,
    auxiliary::read_aux_recorded, bib::read_databases_recorded, input_error,
    log::LOG_LIMIT_MESSAGE, style::run_style_recorded,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum JobStatus {
    Success = 0,
    #[default]
    NativeFailure = 1,
    BibliographyError = 2,
}

#[derive(Debug)]
pub struct PreparedJob {
    pub bbl: Option<Vec<u8>>,
    pub log: Vec<u8>,
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub status: JobStatus,
}

/// Run BibTeX without publishing files. The resolver receives each reference
/// as written in the AUX, its kind, and the maximum permitted byte count.
/// Missing files and invalid names are bibliography errors. Other I/O errors stop the job.
pub fn prepare_job(
    main: InputFile,
    min_crossrefs: usize,
    mut resolve: impl FnMut(&Reference, Kind, usize) -> io::Result<InputFile>,
) -> PreparedJob {
    let location = main.location(0, 0);
    let mut log = JobLog::new(main.name());
    let aux = read_aux_recorded(
        main,
        |reference, limit| resolve(reference, Kind::Aux, limit),
        Some(&mut log),
    );
    let mut diagnostics = aux.diagnostics;
    let style = aux.data.and_then(|plan| {
        let style = match resolve(plan.style(), Kind::Style, MAX_INPUT_BYTES) {
            Ok(style) => style,
            Err(error) => {
                let reference = plan.style();
                let message = format!("cannot read bibliography style: {error}");
                if input_error(&error) {
                    let name = Kind::Style.requested_name(&reference.name).ok();
                    let name = name
                        .as_deref()
                        .map_or(reference.name.as_slice(), OsStr::as_encoded_bytes);
                    log.style(b"I couldn't open style file ", name);
                } else {
                    log.stop();
                    log.style(b"Latech: ", message.as_bytes());
                }
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    location: reference.location.clone(),
                    message,
                });
                return None;
            }
        };
        log.style(b"The style file: ", style.name());
        let style = run_style_recorded(style, min_crossrefs, Some(&mut log), |schema, log| {
            read_databases_recorded(
                &plan,
                schema,
                |reference, limit| resolve(reference, Kind::Database, limit),
                log,
            )
        });
        diagnostics.extend(style.diagnostics);
        style.data
    });
    let (bbl, messages) = match style {
        Some(StyleOutput { bbl, messages }) => (Some(bbl), messages),
        None => (None, Vec::new()),
    };
    if log.truncated() {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            location,
            message: LOG_LIMIT_MESSAGE.into(),
        });
    }
    let errors = diagnostics
        .iter()
        .filter(|item| item.severity == Severity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
    let (status, bbl) = match (bbl, errors, log.stopped() || log.truncated()) {
        (Some(bytes), 0, false) => (JobStatus::Success, Some(bytes)),
        (_, 1.., false) => (JobStatus::BibliographyError, None),
        _ => (JobStatus::NativeFailure, None),
    };
    PreparedJob {
        bbl,
        log: log.finish(errors, warnings),
        diagnostics,
        messages,
        status,
    }
}
