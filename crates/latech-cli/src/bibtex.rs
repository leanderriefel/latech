use std::{
    error::Error,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use latech_host::bibtex::{FileJob, write_bibliography};

pub(super) const HELP: &str = "
Bibliography:
  latech bibtex <job.aux> [-I directory] [--texlive-root directory] [--texmf-tree directory] [-o output.bbl] [--min-crossrefs count]
  Read AUX, BIB, and BST files. Write the BBL and a BLG job log.
  Search the job directory, then the supplied -I directories and TeX Live filename databases.
  --texlive-root adds texmf-var then texmf-dist in option order. Both must contain ls-R.
  The BBL defaults to job.bbl. The BLG always follows the AUX file name.
  The default cross-reference threshold is 2.
";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let auxiliary = args.next().ok_or("bibtex requires a job.aux input")?;
    if auxiliary == "--help" || auxiliary == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let mut auxiliary = PathBuf::from(auxiliary);
    match auxiliary.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("aux") => {}
        Some(_) => return Err("bibtex input must have the .aux extension".into()),
        None => {
            auxiliary.set_extension("aux");
        }
    }
    let mut output = None;
    let mut include_directories = Vec::new();
    let mut tree_paths = crate::texmf::TreePaths::default();
    let mut min_crossrefs = 2;
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("-I") => include_directories
                .push(PathBuf::from(args.next().ok_or("-I requires a directory")?)),
            Some("--texmf-tree") => tree_paths.add_tree(args.next())?,
            Some("--texlive-root") => tree_paths.add_installation(args.next())?,
            Some("-o") => {
                if output.is_some() {
                    return Err("-o may be given once".into());
                }
                output = Some(PathBuf::from(
                    args.next().ok_or("-o requires an output path")?,
                ));
            }
            Some("--min-crossrefs") => {
                let value = args.next().ok_or("--min-crossrefs requires a count")?;
                min_crossrefs = value
                    .to_str()
                    .ok_or("invalid cross-reference count")?
                    .parse()
                    .map_err(|_| "invalid cross-reference count")?;
            }
            _ => return Err(format!("unknown bibtex option {:?}", option).into()),
        }
    }
    let output = output.unwrap_or_else(|| auxiliary.with_extension("bbl"));
    let report = write_bibliography(FileJob {
        auxiliary: &auxiliary,
        output: &output,
        include_directories: &include_directories,
        texmf_trees: &tree_paths.into_paths(),
        min_crossrefs,
    })?;
    for diagnostic in report.diagnostics {
        eprintln!("{diagnostic}");
    }
    let mut stdout = io::stdout().lock();
    for message in report.messages {
        stdout.write_all(&message)?;
        stdout.write_all(b"\n")?;
    }
    for warning in report.cleanup_warnings {
        eprintln!("latech: warning: {warning}");
    }
    Ok(ExitCode::from(report.status as u8))
}
