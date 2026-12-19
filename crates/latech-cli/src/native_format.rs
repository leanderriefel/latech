//! Explicit native format files. The engine owns the codec; this host owns
//! bounded reads, input capabilities, initialization and atomic publication.
use super::ExecutionLimits;
use latech_core::{
    BinarySource, InputSnapshot, MAX_NATIVE_FORMAT_BYTES, SourceMap, SourceText, TexEngine,
    TexFormat, TexInputMode, TexInteractionMode,
};
use latech_host::{LocalFiles, PrimaryOutput, TexLiveTree, ValidatedOutputs};
use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

mod replay;
pub(super) use replay::replay;

pub(super) const HELP: &str = "\nNative format snapshots:\n  latech make-format <init.tex> [--pdftex-compat] [-o output.ltf] [-I directory] [--texlive-root directory] [--texmf-tree directory] [--input-mode unicode|classic-bytes] [--code-limits native|tex82|etex] [--max-tokens count] [--interaction=nonstopmode|scrollmode]\n  latech migrate-format <saved.ltf> -o <snapshot.ltf>\n  latech upgrade-format <saved.ltf> -o <snapshot.ltf>\n  latech source-dvi <job.tex> --format saved.ltf [source-dvi options]\n  latech source-pdf <job.tex> --format saved.ltf [source-pdf options]\n  latech run-format --format <saved.ltf> <job.tex> [--code-limits native|tex82|etex] [--typeset] [-I directory] [--texlive-root directory] [--texmf-tree directory] [--managed-output path] [--max-tokens count]\n  --texlive-root adds texmf-var then texmf-dist in option order. Both must contain ls-R.\n  --pdftex-compat selects classic-byte input and pdfTeX 1.40.29 compatibility metadata during initialization.\n  --code-limits selects numeric character table and register bounds independently of input mode. Native is the default. tex82 limits both to 255. etex permits registers through 32767 and character codes through 255. Saved formats inherit their limits and reject conflicting overrides.\n  upgrade-format reuses eligible profile 2 state with profile 3 replay behavior.\n  --typeset executes paragraph layout and shipout without painting a PDF.\n  Explicit native snapshots with bounded loading and versioned execution profiles. Rebuild the snapshot when its initialization dependencies change. Saved input mode is inherited; conflicting overrides fail. File providers, search roots and output grants must be supplied again for each job. See docs/NATIVE-FORMAT.md.\n";

pub(super) struct Captured {
    pub format: TexFormat,
    pub map: SourceMap,
    pub diagnostics: usize,
}

pub(super) fn read_source(path: &Path) -> Result<String, Box<dyn Error>> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut source = String::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut source)?;
    if source.len() as u64 > LIMIT {
        return Err(format!("source input exceeds 16 MiB: {}", path.display()).into());
    }
    Ok(source)
}

pub(super) fn read_source_snapshot(
    path: &Path,
    mode: TexInputMode,
) -> Result<InputSnapshot, Box<dyn Error>> {
    let text = if mode == TexInputMode::Unicode {
        SourceText::utf8(read_source(path)?)
    } else {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(latech_core::MAX_SOURCE_TEXT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        SourceText::from_bytes(bytes)?
    };
    Ok(InputSnapshot {
        path: path.to_string_lossy().into_owned(),
        text,
    })
}

pub(super) fn initialization_mode(
    mode: Option<TexInputMode>,
    pdftex_compat: bool,
) -> Result<TexInputMode, &'static str> {
    match (mode, pdftex_compat) {
        (Some(TexInputMode::Unicode), true) => {
            Err("--pdftex-compat conflicts with --input-mode unicode")
        }
        (_, true) => Ok(TexInputMode::ClassicBytes),
        (mode, false) => Ok(mode.unwrap_or_default()),
    }
}

pub(super) fn capture(
    init: &Path,
    roots: &[PathBuf],
    trees: &[Rc<TexLiveTree>],
    limits: ExecutionLimits,
    mode: TexInputMode,
    interaction: Option<TexInteractionMode>,
    pdftex_compat: bool,
) -> Result<Captured, Box<dyn Error>> {
    let source = read_source_snapshot(init, mode)?;
    let mut files = LocalFiles::new(init.parent().ok_or("initialization has no parent")?);
    for root in roots {
        files.add_root(root.clone());
    }
    for tree in trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    let mut engine = TexEngine::initialization_with_source(source, mode, &mut files)?;
    super::apply_print_layout(&mut engine)?;
    limits.set_initial_codes(&mut engine)?;
    if pdftex_compat {
        engine.enable_pdftex_compatibility()?;
    }
    engine.enable_format_capture()?;
    if let Some(mode) = interaction {
        engine.enable_error_recovery(mode)?;
    }
    limits.set_token_budget(&mut engine)?;
    if let Err(error) = engine.run_format_initialization() {
        super::report_project_diagnostics(engine.source_map(), Some(&error));
        return Err("source format initialization failed".into());
    }
    let format = engine.capture_format().map_err(|error| {
        super::report_project_diagnostics(engine.source_map(), Some(&error));
        "source format capture failed"
    })?;
    Ok(Captured {
        format,
        diagnostics: engine.diagnostic_count(),
        map: engine.take_source_map(),
    })
}

pub(super) fn load(path: &Path) -> Result<(TexFormat, usize), Box<dyn Error>> {
    load_with(path, TexFormat::from_bytes)
}

fn load_with(
    path: &Path,
    decode: fn(&[u8]) -> Result<TexFormat, String>,
) -> Result<(TexFormat, usize), Box<dyn Error>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err("native format input is not a regular file".into());
    }
    if metadata.len() > MAX_NATIVE_FORMAT_BYTES as u64 {
        return Err("native format exceeds 256 MiB".into());
    }
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(metadata.len())?)?;
    file.take(MAX_NATIVE_FORMAT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_NATIVE_FORMAT_BYTES {
        return Err("native format exceeds 256 MiB".into());
    }
    let format = decode(&bytes)?;
    Ok((format, bytes.len()))
}

pub(super) enum Rewrite {
    Migrate,
    Upgrade,
}

pub(super) fn rewrite(
    mut args: impl Iterator<Item = OsString>,
    operation: Rewrite,
) -> Result<ExitCode, Box<dyn Error>> {
    let (command, action) = match operation {
        Rewrite::Migrate => ("migrate-format", "Migrated"),
        Rewrite::Upgrade => ("upgrade-format", "Upgraded"),
    };
    let input = args.next().ok_or(HELP)?;
    if input == "--help" || input == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    if args.next().is_none_or(|option| option != "-o") {
        return Err(format!("{command} expects -o <snapshot.ltf>").into());
    }
    let output = PathBuf::from(
        args.next()
            .ok_or_else(|| format!("{command} requires an output path"))?,
    );
    if args.next().is_some() {
        return Err(format!("{command} expects exactly one output path").into());
    }
    let input = fs::canonicalize(input)?;
    if fs::canonicalize(&output).is_ok_and(|destination| destination == input) {
        return Err(format!(
            "primary output path refers to an input dependency: {}",
            output.display()
        )
        .into());
    }
    let (format, byte_len) = match operation {
        Rewrite::Migrate => load(&input)?,
        Rewrite::Upgrade => load_with(&input, TexFormat::upgrade_replay_from_bytes)?,
    };
    let source_map = format.source_map();
    let mut protected = SourceMap {
        sources: source_map.sources.clone(),
        binary_sources: source_map.binary_sources.clone(),
        main_source: source_map.main_source,
        ..SourceMap::default()
    };
    if let Some(path) = input.to_str() {
        protected.binary_sources.push(BinarySource {
            path: path.to_owned(),
            byte_len,
            loaded_from: source_map.main_origin(),
        });
    }
    let outputs = validate_outputs(&protected, &output, &[], None)?;
    let bytes = format.to_bytes()?;
    super::publish_outputs(outputs, &protected, Some(PrimaryOutput::Last(&bytes)))?;
    println!(
        "{action} native format to {} ({} bytes)",
        output.display(),
        bytes.len()
    );
    Ok(ExitCode::SUCCESS)
}

/// ls-R is a host configuration input, not a TeX resource or a saved lookup
/// capability. Protect it without charging it to the engine's binary budget.
pub(super) fn validate_outputs(
    map: &SourceMap,
    primary: &Path,
    trees: &[Rc<TexLiveTree>],
    initialization: Option<(&SourceMap, usize)>,
) -> Result<ValidatedOutputs, Box<dyn Error>> {
    let outputs = if let Some((initialization, first_output)) = initialization {
        latech_host::validate_outputs_with_initialization(
            map,
            Some(primary),
            initialization,
            first_output,
        )?
    } else {
        latech_host::validate_outputs(map, Some(primary))?
    };
    validate_tree_outputs(map, Some(primary), trees)?;
    Ok(outputs)
}

fn validate_tree_outputs(
    map: &SourceMap,
    primary: Option<&Path>,
    trees: &[Rc<TexLiveTree>],
) -> Result<(), Box<dyn Error>> {
    if !trees.is_empty() {
        let configuration = SourceMap {
            binary_sources: trees
                .iter()
                .map(|tree| BinarySource {
                    path: tree.root().join("ls-R").to_string_lossy().into_owned(),
                    byte_len: tree.statistics().database_bytes,
                    loaded_from: map.main_origin(),
                })
                .collect(),
            generated_files: map.generated_files.clone(),
            ..SourceMap::default()
        };
        latech_host::validate_outputs(&configuration, primary)?;
    }
    Ok(())
}

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let input = args.next().ok_or(HELP)?;
    if input == "--help" || input == "-h" {
        print!("{HELP}{}", super::INTERACTION_HELP);
        return Ok(ExitCode::SUCCESS);
    }
    let input = PathBuf::from(input);
    let mut output = input.with_extension("ltf");
    let mut output_seen = false;
    let mut roots = Vec::new();
    let mut tree_paths = crate::texmf::TreePaths::default();
    let mut limits = ExecutionLimits::default();
    let mut mode = None;
    let mut interaction = None;
    let mut pdftex_compat = false;
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("-o") if !output_seen => {
                output = PathBuf::from(args.next().ok_or("-o requires an output path")?);
                output_seen = true;
            }
            Some("-I" | "--include-directory") if roots.len() < 64 => {
                let path = fs::canonicalize(args.next().ok_or("-I requires a directory")?)?;
                if !path.is_dir() {
                    return Err("-I requires a directory".into());
                }
                roots.push(path);
            }
            Some("--texmf-tree") => tree_paths.add_tree(args.next())?,
            Some("--texlive-root") => tree_paths.add_installation(args.next())?,
            Some("--code-limits") => limits.parse_codes(args.next())?,
            Some("--max-tokens") if limits.tokens.is_none() => {
                let value = args.next().ok_or("--max-tokens requires a count")?;
                limits.tokens = Some(value.to_str().ok_or("token count must be UTF-8")?.parse()?);
            }
            Some("--pdftex-compat") if !pdftex_compat => pdftex_compat = true,
            Some("--input-mode") if mode.is_none() => {
                mode = Some(
                    match args.next().as_deref().and_then(|mode| mode.to_str()) {
                        Some("unicode") => TexInputMode::Unicode,
                        Some("classic-bytes") => TexInputMode::ClassicBytes,
                        _ => return Err("--input-mode requires unicode or classic-bytes".into()),
                    },
                );
            }
            Some(option) if option == "--interaction" || option.starts_with("--interaction=") => {
                super::parse_interaction_option(option, &mut args, &mut interaction)?;
            }
            _ => {
                return Err(format!(
                    "unknown, repeated, or excessive make-format option: {option:?}\n{HELP}"
                )
                .into());
            }
        }
    }
    let input = fs::canonicalize(input)?;
    let trees = tree_paths.load()?;
    let mode = initialization_mode(mode, pdftex_compat)?;
    let captured = capture(
        &input,
        &roots,
        &trees,
        limits,
        mode,
        interaction,
        pdftex_compat,
    )?;
    let bytes = captured.format.to_bytes()?;
    // Saving a format may publish its initialization's staged files once.
    // The primary snapshot must also protect every input retained by that
    // snapshot, including stream/generated snapshots and metadata probes.
    let mut protected = captured.format.source_map().clone();
    protected.stream_sources.clear();
    protected.generated_sources.clear();
    protected.managed_sources.clear();
    protected.managed_metadata_sources.clear();
    validate_outputs(&protected, &output, &trees, None)?;
    let outputs = validate_outputs(&captured.map, &output, &trees, None)?;
    super::publish_outputs(outputs, &captured.map, Some(PrimaryOutput::Last(&bytes)))?;
    super::report_project_diagnostics(&captured.map, None);
    println!(
        "Saved native format to {} ({} bytes; {} initialization tokens, {} source snapshots, {} generated file(s)); input mode {:?}",
        output.display(),
        bytes.len(),
        captured.format.initialization_token_count(),
        captured.format.source_map().sources.len(),
        captured.map.generated_files.len(),
        captured.format.input_mode()
    );
    Ok(if captured.diagnostics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
