use std::{
    error::Error,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use latech_host::biblatex::{FileJob, write_bibliography};

pub(super) const HELP: &str = "
Bibliography (BibLaTeX):
  latech biber <job.bcf> [-I directory] [--texlive-root directory] [--texmf-tree directory] [-o output.bbl]
  Read a BibLaTeX control file and BibTeX databases. Write a BibLaTeX BBL and a job log.
  Search the job directory, then the supplied -I directories and TeX Live filename databases.
  --texlive-root adds texmf-var then texmf-dist in option order. Both must contain ls-R.
  The BBL defaults to job.bbl. The BLG always follows the BCF file name.
";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let control = args.next().ok_or("biber requires a job.bcf input")?;
    if control == "--help" || control == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let mut control = PathBuf::from(control);
    match control.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("bcf") => {}
        Some(_) => return Err("biber input must have the .bcf extension".into()),
        None => {
            control.set_extension("bcf");
        }
    }
    let mut output = None;
    let mut include_directories = Vec::new();
    let mut tree_paths = crate::texmf::TreePaths::default();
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
            _ => return Err(format!("unknown biber option {:?}", option).into()),
        }
    }
    let output = output.unwrap_or_else(|| control.with_extension("bbl"));
    let report = write_bibliography(FileJob {
        control: &control,
        output: &output,
        include_directories: &include_directories,
        texmf_trees: &tree_paths.into_paths(),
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
