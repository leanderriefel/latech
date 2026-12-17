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

#[cfg(test)]
mod tests {
    use super::*;

    fn run(style: &str, database: &[u8]) -> PreparedJob {
        run_citations(style, database, "b,a")
    }

    fn run_citations(style: &str, database: &[u8], citations: &str) -> PreparedJob {
        let aux = format!("\\citation{{{citations}}}\n\\bibstyle{{check}}\n\\bibdata{{refs}}\n");
        prepare_job(
            InputFile::new("main.aux", aux.into_bytes()),
            3,
            |_, kind, _| {
                Ok(match kind {
                    Kind::Style => InputFile::new("check.bst", style.as_bytes().to_vec()),
                    Kind::Database => InputFile::new("refs.bib", database.to_vec()),
                    Kind::Aux => unreachable!(),
                })
            },
        )
    }

    #[test]
    fn tied_sort_keys_preserve_citation_order_with_inherited_fields() {
        let style = r#"
ENTRY { author title year } {} {}
FUNCTION {article} {}
FUNCTION {sortkey} { year 'sort.key$ := }
FUNCTION {show} {
  cite$ write$ ":" write$
  author #1 "{vv~}{ll}{, jj}{, f.}" format.name$ write$
  " / " write$ title write$ " / " write$ year write$ newline$
}
READ
ITERATE {SoRtKeY}
SORT
ITERATE {SHOW}
"#;
        let database = br#"
@string{prefix = "A " # "{TeX}"}
@article{a, author={{Research and Data}}, title="An {ABC} report", crossref={p}}
@article{b, author={de la Cruz, Jr., Juan-Paul and M. Lee}, title=PREFIX # " study", crossref={p}}
@article{p, year=2020}
"#;
        let job = run(style, database);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty());
        assert_eq!(job.bbl.unwrap(), b"b:de~la Cruz, Jr., J.-P. / A {TeX} study / 2020\na:{Research and Data} / An {ABC} report / 2020\n");
    }

    #[test]
    fn many_tied_rows_keep_inherited_values_and_formatted_names() {
        use std::fmt::Write;

        let style = r#"
ENTRY { author title year } {} {}
FUNCTION {article} {}
FUNCTION {key} { year 'sort.key$ := }
FUNCTION {show} {
  cite$ ":" * title #1 #4 substring$ * ":" *
  author #2 "{vv~}{ll}{, jj}{, f.}" format.name$ * ":" * year * write$ newline$
}
READ
ITERATE {key}
SORT
ITERATE {show}
"#;
        let mut database = String::from("@string{team = \"{Research and Data} AnD \"}\n");
        let mut citations = Vec::new();
        for i in (0..256).rev() {
            citations.push(format!("c{i}"));
            writeln!(
                database,
                "@article{{c{i}, title={{T{i:03} extra}}, author=team # {{de la Cruz, Jr., Juan-Paul}}, crossref={{p{}}}}}",
                i / 2
            )
            .unwrap();
        }
        for i in 0..128 {
            writeln!(database, "@article{{p{i}, year={}}}", 2020 + i % 2).unwrap();
        }
        let job = run_citations(style, database.as_bytes(), &citations.join(","));
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty());
        let mut expected = String::new();
        for year in [2020, 2021] {
            for i in (0..256).rev().filter(|i| 2020 + (i / 2) % 2 == year) {
                writeln!(expected, "c{i}:T{i:03}:de~la Cruz, Jr., J.-P.:{year}").unwrap();
            }
        }
        assert_eq!(job.bbl.unwrap(), expected.as_bytes());
    }

    #[test]
    fn malformed_concatenation_recovers_before_the_next_record() {
        let style = "ENTRY { title } {} {} FUNCTION {article} {} READ FUNCTION {show} { title top$ } ITERATE {show}";
        let database = b"@article{a,title={stale} # ,}\n@article{b,title={ M\xff } # {  text},title={ignored}}";
        let job = run(style, database);
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(job.bbl.is_none());
        assert_eq!(job.messages, [b"M\xff text".to_vec(), b"title".to_vec()]);
        let messages: Vec<_> = job.diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "expected BIB value part",
                r#"ignoring extra "title" field in entry "b""#
            ]
        );
    }

    #[test]
    fn normalized_value_limit_charges_only_the_first_space_across_atoms() {
        let style = "ENTRY { title } {} {} FUNCTION {article} {} READ";
        let text = "x".repeat(1024 * 1024 - 1);
        for tail in ["", "x"] {
            let database =
                format!("@article{{a,title={{{text} }} # {{ \t\r\n{tail}}}}} @article{{b,}}");
            let job = run(style, database.as_bytes());
            if tail.is_empty() {
                assert_eq!(job.status, JobStatus::Success);
                assert!(job.diagnostics.is_empty());
            } else {
                assert_eq!(job.status, JobStatus::NativeFailure);
                assert!(job.bbl.is_none());
                let error = &job.diagnostics[0];
                assert_eq!(error.message, "bibliography value exceeds 1 MiB");
                let span = error.location.span;
                assert_eq!(&database[span.start..span.end], " \t\r\nx");
            }
        }
    }

    #[test]
    fn unknown_style_symbols_point_to_the_name_without_the_quote() {
        for name in ["Unknown", "'Unknown"] {
            let style = format!("FUNCTION {{test}} {{ {{ {name} }} }}");
            let job = run(&style, b"");
            assert_eq!(job.status, JobStatus::BibliographyError);
            assert!(job.bbl.is_none());
            let diagnostic = &job.diagnostics[0];
            assert_eq!(diagnostic.message, r#"unknown BST symbol "Unknown""#);
            let span = diagnostic.location.span;
            assert_eq!(&style[span.start..span.end], "Unknown");
        }
    }

    #[test]
    fn indirect_calls_resume_after_empty_bodies_fields_and_loops() {
        let style = r#"
ENTRY { title } { count } {}
FUNCTION {article} { title missing$ { "?" } 'title if$ }
FUNCTION {noop} {}
FUNCTION {book} { "" noop }
FUNCTION {show} {
  #2 'count :=
  { count #0 > }
  { cite$ write$ call.type$ write$ count #1 - 'count := }
  while$
  newline$
}
READ
SORT
ITERATE {show}
REVERSE {show}
"#;
        let job = run_citations(
            style,
            b"@article{a,title={\xff}} @book{b,} @article{c,}",
            "c,b,a",
        );
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty());
        assert_eq!(
            job.bbl.unwrap(),
            b"c?c?\nbb\na\xffa\xff\na\xffa\xff\nbb\nc?c?\n"
        );
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains("call.type$ -- 12\n"));
        assert!(log.contains("if$ -- 8\n"));
        assert!(log.contains("while$ -- 6\n"));
    }

    #[test]
    fn only_a_tail_call_can_dispatch_at_the_last_allowed_depth() {
        use std::fmt::Write;

        for suffix in ["", "skip$"] {
            let mut style = format!(
                r#"ENTRY {{}} {{}} {{}} FUNCTION {{article}} {{}} READ
FUNCTION {{f0}} {{ #1 {{ "ok" }} {{ "bad" }} if$ {suffix} }}
"#
            );
            for i in 1..127 {
                writeln!(style, "FUNCTION {{f{i}}} {{ f{} skip$ }}", i - 1).unwrap();
            }
            style.push_str("FUNCTION {show} { f126 write$ newline$ } EXECUTE {show}");
            let job = run(&style, b"@article{a,} @article{b,}");
            if suffix.is_empty() {
                assert_eq!(job.status, JobStatus::Success);
                assert_eq!(job.bbl.unwrap(), b"ok\n");
            } else {
                assert_eq!(job.status, JobStatus::NativeFailure);
                let error = &job.diagnostics[0];
                assert_eq!(error.message, "BST function call depth exceeded");
                let span = error.location.span;
                assert_eq!(&style[span.start..span.end], "if$");
            }
        }
    }

    #[test]
    fn tail_call_reports_the_failing_instruction_and_retains_prior_warnings() {
        let style = r#"ENTRY {} {} {}
FUNCTION {article} {}
FUNCTION {fail} { "before" warning$ pop$ }
FUNCTION {test} { #1 'FaIL 'skip$ if$ }
READ
ITERATE {test}"#;
        let job = run(style, b"@article{a,} @article{b,}");
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(job.bbl.is_none());
        let messages: Vec<_> = job.diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(messages, ["before", "BST stack underflow"]);
        let span = job.diagnostics[1].location.span;
        assert_eq!(&style[span.start..span.end], "pop$");
        assert!(String::from_utf8(job.log).unwrap().contains(
            "Warning--before\nBST stack underflow for entry b\nwhile executing---line 6 of file check.bst\n"
        ));
    }
}
