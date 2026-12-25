use super::{HELP, load, read_source_snapshot, validate_tree_outputs};
use latech_core::BinarySource;
use latech_host::LocalFiles;
use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{self, BufWriter, Write},
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
};

pub(crate) fn replay(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let snapshot = args.next().ok_or(HELP)?;
    if snapshot == "--help" || snapshot == "-h" {
        print!("{HELP}{}", crate::INTERACTION_HELP);
        return Ok(ExitCode::SUCCESS);
    }
    let input = fs::canonicalize(args.next().ok_or("run-format expects a job source")?)?;
    let directory = input.parent().ok_or("format job input has no parent")?;
    let mut files = LocalFiles::new(directory);
    let mut roots = 0;
    let mut tree_paths = crate::texmf::TreePaths::default();
    let mut limits = crate::ExecutionLimits::default();
    let mut interaction = None;
    let mut typeset = false;
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("-I" | "--include-directory") if roots < 64 => {
                let path = fs::canonicalize(args.next().ok_or("-I requires a directory")?)?;
                if !path.is_dir() {
                    return Err("-I requires a directory".into());
                }
                files.add_root(path);
                roots += 1;
            }
            Some("--texmf-tree") => tree_paths.add_tree(args.next())?,
            Some("--texlive-root") => tree_paths.add_installation(args.next())?,
            Some("--managed-output") => {
                let path = PathBuf::from(args.next().ok_or("--managed-output requires a path")?);
                files.manage_output(&directory.join(path))?;
            }
            Some("--code-limits") => limits.parse_codes(args.next())?,
            Some("--max-tokens") if limits.tokens.is_none() => {
                let value = args.next().ok_or("--max-tokens requires a count")?;
                limits.tokens = Some(value.to_str().ok_or("token count must be UTF-8")?.parse()?);
            }
            Some(option) if option == "--interaction" || option.starts_with("--interaction=") => {
                crate::parse_interaction_option(option, &mut args, &mut interaction)?;
            }
            Some("--typeset") if !typeset => typeset = true,
            _ => {
                return Err(format!(
                    "unknown, repeated, or excessive run-format option: {option:?}"
                )
                .into());
            }
        }
    }

    let trees = tree_paths.load()?;
    for tree in &trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    let snapshot = fs::canonicalize(snapshot)?;
    let (format, byte_len) = load(&snapshot)?;
    limits.check_format(&format)?;
    let source = read_source_snapshot(&input, format.input_mode())?;
    let mut engine = match format.start_job_with_source(source, &mut files) {
        Ok(engine) => engine,
        Err(error) => {
            crate::report_project_error(format.source_map(), &error);
            return Ok(ExitCode::FAILURE);
        }
    };
    crate::apply_print_layout(&mut engine)?;
    limits.set_token_budget(&mut engine)?;
    if let Some(mode) = interaction {
        engine.enable_error_recovery(mode)?;
    }
    let (mut map, diagnostics, shipped_pages) = if typeset {
        engine.enable_source_typesetting()?;
        match latech_pdf::execute_source(&mut engine) {
            Ok(job) => (job.map, job.diagnostics, job.pages.pages().len()),
            Err(failure) => {
                crate::report_project_diagnostics(&failure.source_map, Some(&failure.error));
                return Ok(ExitCode::FAILURE);
            }
        }
    } else {
        let mut out = BufWriter::new(io::stdout().lock());
        loop {
            match engine.next() {
                Ok(Some(token)) => crate::write_expanded_token(&mut out, &engine, token)?,
                Ok(None) => break,
                Err(error) => {
                    out.flush()?;
                    crate::report_project_diagnostics(&engine.take_source_map(), Some(&error));
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
        out.flush()?;
        (
            engine.take_source_map(),
            engine.diagnostic_count(),
            engine.shipped_pages().len(),
        )
    };
    let execution_tokens = engine.execution_token_count();
    // The .ltf files and tree indexes are host configuration inputs. Protect
    // them from output replacement without granting them to the TeX provider.
    map.binary_sources.push(BinarySource {
        path: snapshot.to_string_lossy().into_owned(),
        byte_len,
        loaded_from: map.main_origin(),
    });
    let outputs = latech_host::validate_outputs(&map, None)?;
    validate_tree_outputs(&map, None, &trees)?;
    crate::publish_outputs(outputs, &map, None)?;
    crate::report_project_diagnostics(&map, None);
    eprintln!(
        "Expanded saved source-format job ({execution_tokens} job raw tokens, {} generated file(s), {shipped_pages} shipped semantic page(s)); no PDF serialization",
        map.generated_files.len(),
    );
    Ok(if diagnostics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
