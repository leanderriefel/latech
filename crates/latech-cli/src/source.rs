//! Host policy and publication for executed source pages.
use super::ExecutionLimits;
use latech_core::{BinarySource, SourceMap, TexEngine, TexInputMode, TexInteractionMode};
use latech_host::{InputJournal, LocalFiles, MatchInputs, PrefixInputs, TexLiveTree};
use latech_pdf::{
    SourceBackend, SourcePaintError, SourcePaintOptions, execute_source, paint_source,
};
use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

mod auxiliary_cache;
use auxiliary_cache::{Cache, Rehearsals, Results};
mod build;
mod passes;
use passes::Passes;

const PDF_HELP: &str = "Usage: latech source-pdf <job.tex> [-o output.pdf] [--init init.tex | --format saved.ltf] [--pdftex-compat] [--input-mode unicode|classic-bytes] [--code-limits native|tex82|etex] [-I directory] [--texlive-root directory] [--texmf-tree directory] [--font-map tex-name=font.pfb] [--dvips-map file.map] [--encoding tex-name=font.enc] [--unicode-map tex-name=glyphlist.txt] [--backend dvips] [--ps-header name=path] [--eps name=path] [--managed-output path] [--rerun] [--max-passes count] [--bibtex] [--biber] [--max-tokens count] [--paper-sp width height] [--offset-sp x y]\n\
--rerun repeats TeX in memory until generated files stabilize. --max-passes (2 through 16, default 6), --bibtex (native BibTeX on the job AUX) and --biber (native BibLaTeX/Biber on the job BCF) each imply --rerun. Grant replaceable auxiliary inputs with --managed-output. Only a stable, error-free job publishes files.\n\
--format restores a compatible native snapshot and inherits its input mode. Use either --format or --init. Input defaults to Unicode scalars. --pdftex-compat selects classic-byte input and pdfTeX compatibility metadata for fresh source jobs and --init. classic-bytes passes physical bytes through TeX catcodes, including non-UTF-8 input. Supply search roots and output grants for each job.\n\
--code-limits selects numeric bounds independently of input mode. Fresh jobs default to native. tex82 limits character codes and registers to 255. etex keeps the character limit and permits registers through 32767. --format inherits the saved limits and rejects conflicts.\n\
--texlive-root adds texmf-var then texmf-dist in option order. Both need ls-R. For text and images, the first file in ls-R wins within tex/latex or tex/generic. Use at most 16 distinct trees across both options.\n\
--texmf-tree parses directory/ls-R once for init and job. Local and -I roots precede ordered trees for TeX source and metrics. Database names match exactly. For --texmf-tree, equal-tier collisions require disambiguation.\n\
Font bindings use --font-map first, then matching --dvips-map records, then the indexed pdftex.map (native) or psfonts.map (dvips). Supply both the tree with the generated map (usually texmf-var) and the tree with the fonts and encodings (usually texmf-dist). Supported map records specify PFB programs and literal ReEncodeFont vectors. Unmapped metric fonts can use .vf files from local roots or indexed fonts/vf directories. Bind their physical fonts by name.\n\
The native backend also accepts --font-map tex-name=font.600pk. For unmapped fonts it looks for name.<dpi>pk or name.pk in local roots and indexed fonts/pk directories. It uses \\pdfpkresolution from the first PDF page or immediate form, clamped to 72..8000 dpi, scaled by the font size divided by its design size. Latech never generates missing bitmaps.\n\
The optional dvips backend loads exact --ps-header grants before looking up .pro files under the indexed dvips subtree. --eps grants a named ASCII vector EPS file to a dvips PSfile special. A bare PSfile can include the final staged contents of a file granted with --managed-output. Unimplemented operations fail before PDF or AUX publication. See docs/SOURCE-PDF.md.\n";

const DVI_HELP: &str = "Usage: latech source-dvi <job.tex> [-o output.dvi] [--init init.tex | --format saved.ltf] [--pdftex-compat] [--input-mode unicode|classic-bytes] [--code-limits native|tex82|etex] [-I directory] [--texlive-root directory] [--texmf-tree directory] [--managed-output path] [--rerun] [--max-passes count] [--bibtex] [--biber] [--max-tokens count]\n\
Write classic DVI beside the input by default. DVI retains TeX font references and raw specials. Supply the font metrics through local directories or indexed trees. Positive \\pdfoutput requires source-pdf.\n\
--format inherits the saved input mode. Fresh jobs and --init default to Unicode. --pdftex-compat selects classic bytes and pdfTeX compatibility metadata.\n\
--code-limits selects numeric bounds independently of input mode. Fresh jobs default to native. tex82 limits character codes and registers to 255. etex keeps the character limit and permits registers through 32767. --format inherits the saved limits and rejects conflicts.\n\
--texlive-root adds texmf-var then texmf-dist. For installed text and images, the first file in ls-R wins within tex/latex or tex/generic. Each --texmf-tree needs an ls-R index and rejects ambiguous matches. Local and -I directories take precedence.\n\
--managed-output grants permission to replace a job auxiliary input. --rerun repeats TeX until generated files stabilize. --max-passes (2 through 16, default 6), --bibtex and --biber imply --rerun. Reruns publish only after an error-free, stable pass.\n";

pub(super) enum Target {
    Pdf(SourcePaintOptions),
    Dvi,
}

impl Target {
    fn extension(&self) -> &'static str {
        match self {
            Self::Pdf(_) => "pdf",
            Self::Dvi => "dvi",
        }
    }

    fn help(&self) -> &'static str {
        match self {
            Self::Pdf(_) => PDF_HELP,
            Self::Dvi => DVI_HELP,
        }
    }
}

struct Config {
    build: bool,
    fresh: bool,
    verbose: bool,
    input: PathBuf,
    output: PathBuf,
    init: Option<PathBuf>,
    format: Option<PathBuf>,
    input_mode: Option<TexInputMode>,
    pdftex_compat: bool,
    roots: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
    target: Target,
    managed: Vec<PathBuf>,
    limits: ExecutionLimits,
    interaction: Option<TexInteractionMode>,
    passes: passes::Options,
}

fn assignment(value: OsString, map: &mut BTreeMap<String, String>) -> Result<(), Box<dyn Error>> {
    let value = value.to_str().ok_or("mapping must be UTF-8")?;
    let (key, path) = value.split_once('=').ok_or("mapping requires name=path")?;
    if key.is_empty() || path.is_empty() || map.len() == 256 {
        return Err(
            "mapping names/paths must be nonempty; at most 256 mappings are allowed".into(),
        );
    }
    if map.insert(key.to_owned(), path.to_owned()).is_some() {
        return Err(format!("duplicate mapping for {key:?}").into());
    }
    Ok(())
}

impl Config {
    fn parse(
        target: Target,
        build: bool,
        input: OsString,
        mut args: impl Iterator<Item = OsString>,
    ) -> Result<(Self, crate::texmf::TreePaths), Box<dyn Error>> {
        let input = PathBuf::from(input);
        let mut value = Self {
            build,
            fresh: false,
            verbose: !build,
            output: input.with_extension(target.extension()),
            input,
            init: None,
            format: None,
            input_mode: None,
            pdftex_compat: false,
            roots: Vec::new(),
            trees: Vec::new(),
            target,
            managed: Vec::new(),
            limits: ExecutionLimits::default(),
            interaction: None,
            passes: passes::Options::default(),
        };
        let mut tree_paths = crate::texmf::TreePaths::default();
        let mut ps_headers = BTreeMap::new();
        let mut eps = BTreeMap::new();
        let mut dvips = false;
        let mut output_seen = false;
        let mut paper_seen = false;
        let mut offset_seen = false;
        while let Some(option) = args.next() {
            match (option.to_str(), &mut value.target) {
                (Some("--fresh"), _) if build && !value.fresh => value.fresh = true,
                (Some("--verbose"), _) if build && !value.verbose => value.verbose = true,
                (Some("-o"), _) if !output_seen => {
                    value.output = PathBuf::from(args.next().ok_or("-o requires an output path")?);
                    output_seen = true;
                }
                (Some("--init"), _) if value.init.is_none() => {
                    value.init = Some(PathBuf::from(
                        args.next().ok_or("--init requires a source path")?,
                    ));
                }
                (Some("--format"), _) if value.format.is_none() => {
                    value.format = Some(PathBuf::from(
                        args.next()
                            .ok_or("--format requires a native snapshot path")?,
                    ));
                }
                (Some("--pdftex-compat"), _) if !value.pdftex_compat => value.pdftex_compat = true,
                (Some("--input-mode"), _) if value.input_mode.is_none() => {
                    value.input_mode = Some(
                        match args.next().as_deref().and_then(|mode| mode.to_str()) {
                            Some("unicode") => TexInputMode::Unicode,
                            Some("classic-bytes") => TexInputMode::ClassicBytes,
                            _ => {
                                return Err("--input-mode requires unicode or classic-bytes".into());
                            }
                        },
                    );
                }
                (Some("-I" | "--include-directory"), _) if value.roots.len() < 64 => {
                    let path = fs::canonicalize(args.next().ok_or("-I requires a directory")?)?;
                    if !path.is_dir() {
                        return Err("-I requires a directory".into());
                    }
                    value.roots.push(path);
                }
                (Some("--texmf-tree"), _) => tree_paths.add_tree(args.next())?,
                (Some("--texlive-root"), _) => tree_paths.add_installation(args.next())?,
                (Some("--font-map"), Target::Pdf(paint)) => assignment(
                    args.next().ok_or("--font-map requires a mapping")?,
                    &mut paint.font_map,
                )?,
                (Some("--dvips-map"), Target::Pdf(paint)) => {
                    if paint.dvips_maps.len() == 16 {
                        return Err("at most 16 dvips map files may be supplied".into());
                    }
                    paint.dvips_maps.push(
                        args.next()
                            .ok_or("--dvips-map requires a map filename")?
                            .to_str()
                            .ok_or("dvips map filename is not UTF-8")?
                            .to_owned(),
                    );
                }
                (Some("--encoding"), Target::Pdf(paint)) => assignment(
                    args.next().ok_or("--encoding requires a mapping")?,
                    &mut paint.encodings,
                )?,
                (Some("--unicode-map"), Target::Pdf(paint)) => assignment(
                    args.next().ok_or("--unicode-map requires a mapping")?,
                    &mut paint.unicode_map,
                )?,
                (Some("--backend"), Target::Pdf(_)) if !dvips => {
                    if args.next().as_deref() != Some(std::ffi::OsStr::new("dvips")) {
                        return Err(
                            "--backend supports only the explicit bounded dvips backend".into()
                        );
                    }
                    dvips = true;
                }
                (Some("--ps-header"), Target::Pdf(_)) => assignment(
                    args.next().ok_or("--ps-header requires name=path")?,
                    &mut ps_headers,
                )?,
                (Some("--eps"), Target::Pdf(_)) => {
                    assignment(args.next().ok_or("--eps requires name=path")?, &mut eps)?
                }
                (Some("--managed-output"), _) if value.managed.len() < 256 => {
                    value.managed.push(PathBuf::from(
                        args.next().ok_or("--managed-output requires a path")?,
                    ));
                }
                (Some("--rerun"), _) if !value.passes.rerun => value.passes.rerun = true,
                (Some("--bibtex"), _) if !value.passes.bibtex => value.passes.bibtex = true,
                (Some("--biber"), _) if !value.passes.biber => value.passes.biber = true,
                (Some("--max-passes"), _) if value.passes.limit.is_none() => {
                    let count = args.next().ok_or("--max-passes requires a count")?;
                    value
                        .passes
                        .set_limit(count.to_str().ok_or("pass count must be UTF-8")?)?;
                }
                (Some("--code-limits"), _) if !build => value.limits.parse_codes(args.next())?,
                (Some("--max-tokens"), _) if value.limits.tokens.is_none() => {
                    let text = args.next().ok_or("--max-tokens requires a count")?;
                    value.limits.tokens =
                        Some(text.to_str().ok_or("token count must be UTF-8")?.parse()?);
                }
                (Some(option), _)
                    if option == "--interaction" || option.starts_with("--interaction=") =>
                {
                    super::parse_interaction_option(option, &mut args, &mut value.interaction)?;
                }
                (Some("--paper-sp"), Target::Pdf(paint)) if !paper_seen => {
                    let width = args.next().ok_or("--paper-sp requires width and height")?;
                    let height = args.next().ok_or("--paper-sp requires width and height")?;
                    paint.paper.page_width_sp =
                        Some(width.to_str().ok_or("paper width must be UTF-8")?.parse()?);
                    paint.paper.page_height_sp = Some(
                        height
                            .to_str()
                            .ok_or("paper height must be UTF-8")?
                            .parse()?,
                    );
                    paper_seen = true;
                }
                (Some("--offset-sp"), Target::Pdf(paint)) if !offset_seen => {
                    let x = args.next().ok_or("--offset-sp requires x and y")?;
                    let y = args.next().ok_or("--offset-sp requires x and y")?;
                    paint.paper.offset_x_sp = x.to_str().ok_or("offset must be UTF-8")?.parse()?;
                    paint.paper.offset_y_sp = y.to_str().ok_or("offset must be UTF-8")?.parse()?;
                    offset_seen = true;
                }
                _ if build => {
                    return Err(format!(
                        "unknown, repeated, or excessive build option: {option:?}\n{}",
                        build::HELP
                    )
                    .into());
                }
                _ => {
                    return Err(format!(
                        "unknown, repeated, or excessive source-{} option: {option:?}\n{}",
                        value.target.extension(),
                        value.target.help()
                    )
                    .into());
                }
            }
        }
        if value.init.is_some() && value.format.is_some() {
            return Err("--init and --format are mutually exclusive".into());
        }
        if value.passes.bibtex && value.passes.biber {
            return Err("--bibtex and --biber are mutually exclusive".into());
        }
        if value.pdftex_compat {
            if value.format.is_some() {
                return Err("select --pdftex-compat at format capture, not with --format".into());
            }
            value.input_mode = Some(super::native_format::initialization_mode(
                value.input_mode,
                true,
            )?);
        }
        if let Target::Pdf(paint) = &mut value.target {
            if dvips {
                paint.backend = SourceBackend::Dvips {
                    headers: ps_headers,
                    eps,
                };
            } else if !ps_headers.is_empty() {
                return Err("--ps-header requires --backend dvips".into());
            } else if !eps.is_empty() {
                return Err("--eps requires --backend dvips".into());
            }
        }
        if build {
            value.input = build::project(value.input)?;
            if !output_seen {
                value.output = value.input.with_extension("pdf");
            }
        }
        Ok((value, tree_paths))
    }
}

pub(super) fn compact_message(message: &str) -> &str {
    let body = [
        "TeX write: ",
        "TeX write (log): ",
        "TeX message: ",
        "TeX message (log): ",
        "TeX diagnostic: ",
        "TeX diagnostic (log): ",
    ]
    .into_iter()
    .find_map(|prefix| message.strip_prefix(prefix))
    .unwrap_or(message)
    .trim();
    // LaTeX prompts a terminal user for a replacement file. This command
    // has no terminal input stream, so print the actual missing file once.
    if let Some((missing, _)) = body.split_once("\n\nType X to quit or <RETURN> to proceed") {
        return missing.trim_start_matches("! ");
    }
    body.strip_prefix("LaTeX Warning: ").unwrap_or(body)
}

impl Config {
    fn diagnostics(
        &self,
        provider: &LocalFiles,
        map: &SourceMap,
        error: Option<&latech_core::CompileError>,
    ) {
        if self.verbose {
            return super::report_project_diagnostics(map, error);
        }
        let mut missing_input = false;
        let mut visible = map
            .execution_diagnostics()
            .filter_map(|(severity, diagnostic)| {
                if severity == latech_core::Severity::Error {
                    return Some((diagnostic, "error"));
                }
                let message = diagnostic.message.as_str();
                if message.starts_with("TeX input:")
                    || message.starts_with("TeX input (log):")
                    || message.starts_with("TeX shipout:")
                    || message.starts_with("TeX shipout (log):")
                    || message.starts_with("TeX openout:")
                    || message.starts_with("TeX openout (log):")
                    || message
                        .strip_prefix("TeX diagnostic (log):")
                        .is_some_and(|d| d.trim() == "[]")
                {
                    return None;
                }
                if message.starts_with("TeX write") || message.starts_with("TeX message") {
                    if message.contains("! LaTeX Error: File ") && message.contains("not found.") {
                        missing_input = true;
                        return Some((diagnostic, "error"));
                    }
                    if ![
                        "Warning:",
                        "warning:",
                        "Error:",
                        "error:",
                        "WARNING",
                        "ERROR",
                        "Missing character",
                        "Overfull",
                        "Underfull",
                    ]
                    .iter()
                    .any(|key| message.contains(key))
                    {
                        return None;
                    }
                }
                Some((diagnostic, "warning"))
            });
        super::report_messages(map, &mut visible, Some(provider));
        if let Some(error) = error
            && !(missing_input && error.message.starts_with("terminal reads are unavailable"))
        {
            super::report_messages(map, [(error, "error")], Some(provider));
        }
    }
}

/// Output that needs the engine, kept while the next pass's inputs are checked.
enum Prerendered<'a> {
    Dvi(Result<Vec<u8>, latech_core::CompileError>),
    Pdf(
        &'a SourcePaintOptions,
        Result<latech_pdf::SourceRenderData, latech_core::CompileError>,
    ),
}

struct Initialized {
    // Prepared moves through the scoped tree loader on the main thread.
    format: Box<latech_core::TexFormat>,
    map: SourceMap,
    diagnostics: usize,
    format_input: Option<(String, usize)>,
}

fn initialize(
    config: &Config,
    files: &mut LocalFiles,
) -> Result<Option<Initialized>, Box<dyn Error>> {
    if let Some(path) = &config.format {
        let identity = path
            .to_str()
            .ok_or("native format path must be UTF-8")?
            .to_owned();
        let (format, byte_len) = super::native_format::load(path)?;
        config.limits.check_format(&format)?;
        if config
            .input_mode
            .is_some_and(|mode| mode != format.input_mode())
        {
            return Err("--input-mode conflicts with the native format's saved input mode".into());
        }
        return Ok(Some(Initialized {
            format: Box::new(format),
            map: SourceMap::default(),
            diagnostics: 0,
            format_input: Some((identity, byte_len)),
        }));
    }
    let Some(init) = &config.init else {
        return Ok(None);
    };
    let captured = super::native_format::capture(
        init,
        &config.roots,
        &config.trees,
        config.limits,
        config.input_mode.unwrap_or_default(),
        None,
        config.pdftex_compat,
    )?;
    for generated in &captured.map.generated_files {
        files.manage_initialization_output(Path::new(&generated.path))?;
        files.overlay(Path::new(&generated.path), generated.text.as_str())?;
    }
    Ok(Some(Initialized {
        format: Box::new(captured.format),
        map: captured.map,
        diagnostics: captured.diagnostics,
        format_input: None,
    }))
}

fn same_path(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn include_initialization<'a>(
    map: &mut SourceMap,
    initialized: Option<&'a Initialized>,
) -> Option<(&'a SourceMap, usize)> {
    let first_initialization_output = map.generated_files.len();
    if let Some(init) = &initialized {
        for generated in &init.map.generated_files {
            for (index, source) in map.sources.iter().enumerate() {
                if index > map.main_source
                    && same_path(&source.path, &generated.path)
                    && map.source_bytes(source.span) == Some(generated.text.as_bytes())
                    && !map.generated_sources.contains(&index)
                {
                    map.generated_sources.push(index);
                }
            }
            if !map
                .generated_files
                .iter()
                .any(|file| same_path(&file.path, &generated.path))
            {
                map.generated_files.push(generated.clone());
            }
        }
    }
    // The native snapshot has its own bounded read budget. Record its actual
    // byte dependency after painting so it cannot consume the ordinary font
    // and PostScript resource budget or acquire a metadata replacement grant.
    if let Some((path, byte_len)) = initialized.and_then(|init| init.format_input.as_ref()) {
        map.binary_sources.push(BinarySource {
            path: path.clone(),
            byte_len: *byte_len,
            loaded_from: map.main_origin(),
        });
    }
    initialized
        .filter(|init| init.format_input.is_none())
        .map(|init| (&init.map, first_initialization_output))
}

struct Prepared {
    files: LocalFiles,
    source: Option<latech_core::InputSnapshot>,
    initialized: Option<Initialized>,
}

fn prepare(config: &mut Config) -> Result<Prepared, Box<dyn Error>> {
    config.input = fs::canonicalize(&config.input)?;
    if let Some(path) = &mut config.init {
        *path = fs::canonicalize(&path)?;
    }
    if let Some(path) = &mut config.format {
        *path = fs::canonicalize(&path)?;
    }
    // Explicit initialization already has a known mode. Validate its main
    // input before spending work constructing the format. A saved format must
    // first supply its inherited mode before raw input can be interpreted.
    let source = if config.format.is_none() {
        Some(super::native_format::read_source_snapshot(
            &config.input,
            config.input_mode.unwrap_or_default(),
        )?)
    } else {
        None
    };
    let parent = config.input.parent().ok_or("job input has no parent")?;
    let mut files = LocalFiles::new(parent);
    for root in &config.roots {
        files.add_root(root.clone());
    }
    if config.build {
        files.keep_intermediates_in_memory();
        for ext in ["aux", "toc", "lof", "lot", "out", "nav", "snm"] {
            files.manage_output(&config.input.with_extension(ext))?;
        }
    }
    for path in &config.managed {
        files.manage_output(&parent.join(path))?;
    }
    let initialized = initialize(config, &mut files)?;
    Ok(Prepared {
        files,
        source,
        initialized,
    })
}

fn load(
    config: &mut Config,
    paths: &super::texmf::TreePaths,
    stock: Option<&build::Stock>,
) -> Result<Prepared, Box<dyn Error>> {
    // A saved snapshot is self-contained. Fresh initialization can read the trees.
    if (config.format.is_some() || stock.is_some()) && !paths.is_empty() {
        let (trees, prepared) = paths.load_alongside(|| {
            let mut ready = prepare(config)?;
            if let Some(stock) = stock {
                ready.initialized = stock.restore(paths);
            }
            Ok::<_, Box<dyn Error>>(ready)
        })?;
        config.trees = trees;
        prepared
    } else {
        config.trees = paths.load()?;
        prepare(config)
    }
}

impl Config {
    /// Apply this job's settings to a fresh engine.
    fn start(
        &self,
        engine: &mut TexEngine<'_>,
        clock: Option<latech_core::JobClock>,
    ) -> Result<(), Box<dyn Error>> {
        super::apply_print_layout(engine)?;
        if let Some(mode) = self.input_mode {
            engine.set_input_mode(mode)?;
        }
        self.limits.set_token_budget(engine)?;
        if let Some(mode) = self.interaction {
            engine.enable_error_recovery(mode)?;
        }
        if let Some(clock) = clock {
            engine.set_job_clock(clock);
        }
        engine.enable_source_typesetting()?;
        Ok(())
    }
}

pub(super) fn run(
    target: Target,
    args: impl Iterator<Item = OsString>,
) -> Result<ExitCode, Box<dyn Error>> {
    run_job(target, args, false)
}

pub(super) fn build(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    run_job(Target::Pdf(Default::default()), args, true)
}

fn run_job(
    target: Target,
    args: impl Iterator<Item = OsString>,
    build: bool,
) -> Result<ExitCode, Box<dyn Error>> {
    let help = if build { build::HELP } else { target.help() };
    let mut args = args.peekable();
    let input = if build
        && args.peek().is_none_or(|a| {
            a.to_str()
                .is_some_and(|s| s.starts_with('-') && !matches!(s, "-h" | "--help"))
        }) {
        OsString::from(".")
    } else {
        args.next().ok_or(help)?
    };
    if input == "--help" || input == "-h" {
        print!("{help}{}", if build { "" } else { super::INTERACTION_HELP });
        return Ok(ExitCode::SUCCESS);
    }
    let timings = build && std::env::var_os("LATECH_TIMINGS").is_some_and(|v| v == "1");
    let build_started = timings.then(std::time::Instant::now);
    let args: Vec<_> = args.collect();
    let (mut config, mut paths) =
        Config::parse(target, build, input.clone(), args.iter().cloned())?;
    let stock = if build {
        build::configure(&mut config, &mut paths)?
    } else {
        None
    };
    let (mut results, mut forecasts) = Results::open(&config, &paths, stock.as_ref()).unzip();
    if let Some(results) = &results
        && results.reuse(build_started).is_some()
    {
        return Ok(ExitCode::SUCCESS);
    }
    let job_clock = build
        .then(|| {
            latech_core::JobClock::from_unix_seconds(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            )
        })
        .transpose()?;
    let mut rehearsals = forecasts
        .as_mut()
        .zip(job_clock)
        .and_then(|(forecasts, clock)| forecasts.rehearse(&input, &args, clock));
    let Prepared {
        mut files,
        source,
        mut initialized,
    } = load(&mut config, &paths, stock.as_ref())?;
    if let Some(stock) = &stock {
        if initialized.is_none() {
            initialized = Some(stock.capture(&config, &paths)?);
        } else if config.verbose {
            eprintln!("Using cached LaTeX format.");
        }
    }
    for tree in &config.trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    let mode = initialized.as_ref().map_or_else(
        || config.input_mode.unwrap_or_default(),
        |init| init.format.input_mode(),
    );
    let source = match source {
        Some(source) => source,
        None => super::native_format::read_source_snapshot(&config.input, mode)?,
    };
    let cache_started = timings.then(std::time::Instant::now);
    let mut cache = Cache::open(&config, &source, initialized.as_ref(), job_clock);
    if let (Some(cache), Some(init), Some(clock)) = (&cache, &initialized, job_clock)
        && let Some(hit) = cache.try_hit(&config, &source, init, clock, &files, cache_started)
    {
        hit.passes.report()?;
        config.diagnostics(&hit.provider, &hit.job.map, None);
        super::publish_outputs(
            hit.outputs,
            &hit.job.map,
            Some(latech_host::PrimaryOutput::Last(&hit.painted.pdf)),
        )?;
        let code = finish(
            &config,
            &hit.job,
            hit.number,
            true,
            hit.painted.pdf.len(),
            &format!("{} mapped font instance(s), ", hit.painted.mapped_fonts),
            hit.render_started.zip(build_started),
        )?;
        if let Some(results) = results {
            results.save(
                &config,
                &paths,
                stock.as_ref(),
                init,
                hit.dependency,
                &hit.painted.pdf,
                timings,
            );
        }
        return Ok(code);
    }
    let cache_key = cache.as_ref().map(Cache::key);
    let mut passes = Passes::new(&config, &files)?;
    if cache.is_some()
        && let Some(passes) = &mut passes
    {
        passes.observe_bibliography(false);
    }
    let mut next_pass = None;
    // Keeping the previous pass's images spares the next one checking them again.
    let mut _images = Vec::new();
    let mut number = 0;
    let mut produced = Vec::new();
    // The last pass runs on this thread, also from expected inputs.
    if cache.is_none() || passes.is_none() {
        rehearsals = None;
    }
    let mut expected_bibliography = None;
    // The engine keeps `files` borrowed while the passes are settled.
    let base = rehearsals.as_ref().map(|_| files.clone());
    if let Some(ahead) = &rehearsals {
        if let Some((inputs, bibliography)) = ahead.last_inputs(&config, &files) {
            next_pass = Some(inputs);
            expected_bibliography = bibliography;
            number = ahead.last() - 1;
        } else {
            rehearsals = None;
        }
    }
    let mut first = true;
    let mut dependency: Option<auxiliary_cache::Timestamp> = None;
    // This literal only schedules a checkpoint. Its category codes and meaning
    // are still decided by TeX, including when it occurs in a comment or macro.
    const BEGIN: &[u8] = br"\begin{document}";
    let replayable = config.build && initialized.is_some() && config.interaction.is_none();
    let capture_at = replayable
        .then(|| {
            source
                .text
                .as_bytes()
                .windows(BEGIN.len())
                .position(|w| w == BEGIN)
        })
        .flatten();
    let mut preamble: Option<(latech_core::TexPreamble, PrefixInputs)> = None;
    if capture_at.is_some()
        && let (Some(cache), Some(init), Some(clock)) = (&mut cache, &initialized, job_clock)
    {
        let files = next_pass.as_mut().unwrap_or(&mut files);
        preamble = cache.restore(&config, &source, init, clock, files, timings);
    }
    if let Some(started) = build_started {
        eprintln!(
            "Build setup in {:.2} ms",
            started.elapsed().as_secs_f64() * 1000.
        );
    }
    let mut resume = preamble.is_some();
    let mut started = timings.then(std::time::Instant::now);
    loop {
        number += 1;
        let provider = next_pass.as_mut().unwrap_or(&mut files);
        let journal = InputJournal::default();
        // The persistent cache records every executed pass.
        let caching = cache.is_some();
        // An auxiliary input can first appear on pass two. On a mismatch,
        // record the fresh execution so the next pass can use its state.
        let checkpoint = capture_at.filter(|_| first || preamble.is_some());
        first = false;
        let recorded = !resume && (checkpoint.is_some() || (replayable && number == 1));
        let trace = Cache::trace(cache.as_ref(), resume);
        let mut observed;
        let input: &mut dyn latech_core::InputProvider = if cache.is_some() {
            observed = trace.provider(provider);
            &mut observed
        } else {
            provider
        };
        let mut recording;
        let cancelled = || rehearsals.as_ref().is_some_and(Rehearsals::failed);
        let mut engine = if resume && let Some((state, _)) = &preamble {
            if let Some(started) = started {
                eprintln!(
                    "Pass {number} validated preamble inputs in {:.2} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
            }
            state.resume(input)
        } else {
            drop(preamble.take());
            let input: &mut dyn latech_core::InputProvider = if recorded {
                recording = journal.record(input);
                &mut recording
            } else {
                input
            };
            let mut engine = if let Some(init) = &initialized {
                match init.format.start_job_with_source(source.clone(), input) {
                    Ok(engine) => engine,
                    Err(error) => {
                        super::report_project_error(init.format.source_map(), &error);
                        return Ok(ExitCode::FAILURE);
                    }
                }
            } else {
                let mut engine =
                    TexEngine::initialization_with_source(source.clone(), mode, input)?;
                config.limits.set_initial_codes(&mut engine)?;
                if config.pdftex_compat {
                    engine.enable_pdftex_compatibility()?;
                }
                engine
            };
            config.start(&mut engine, job_clock)?;
            if cache.is_some() || results.is_some() {
                engine.watch_startup_date();
            }
            if let Some(offset) = checkpoint {
                engine.capture_preamble_at(offset, |point| {
                    if let Some(cache) = &mut cache {
                        cache.checkpoint(&trace);
                    }
                    let active = journal.is_active();
                    let state = active.then(|| point.capture()).flatten();
                    if let Some(started) = started {
                        eprintln!(
                            "Pass {number} preamble after {:.2} ms (state {}, inputs {active})",
                            started.elapsed().as_secs_f64() * 1000.,
                            state.is_some(),
                        );
                    }
                    // Without a snapshot, the journal still covers the whole pass.
                    preamble = state.and_then(|state| Some((state, journal.checkpoint()?)));
                });
            }
            engine
        };
        if rehearsals.is_some() {
            engine.set_cancellation_check(&cancelled);
        }
        let executed = execute_source(&mut engine);
        let mut history = Vec::new();
        if let Some(ahead) = &rehearsals
            && let (Some(passes), Some(key), Some(init), Some(base)) =
                (&mut passes, cache_key, &initialized, &base)
        {
            let settled = ahead.settle(
                key,
                &config,
                base,
                &init.map,
                passes,
                &mut produced,
                expected_bibliography.as_deref(),
            )?;
            if started.is_some() {
                eprintln!(
                    "Accepted {} of {} passes run ahead",
                    settled.number,
                    ahead.last() - 1
                );
            }
            history = settled.history;
            for (_, _, timestamp) in &history {
                dependency =
                    Some(dependency.map_or(*timestamp, |earlier| earlier.combine(*timestamp)));
            }
            if !settled.complete {
                drop(engine);
                rehearsals = None;
                Cache::settle(&mut cache, history);
                number = settled.number;
                next_pass = settled.inputs;
                // The last pass can stop before it reaches its checkpoint.
                first = preamble.is_none();
                started = timings.then(std::time::Instant::now);
                resume = preamble.as_ref().is_some_and(|(_, inputs)| {
                    inputs.matches(next_pass.as_mut().unwrap_or(&mut files))
                });
                continue;
            }
        }
        let mut job = match executed {
            Ok(value) => value,
            Err(error) => {
                drop(engine);
                config.diagnostics(provider, &error.source_map, Some(&error.error));
                return Ok(ExitCode::FAILURE);
            }
        };
        if let Some(started) = started {
            eprintln!(
                "Pass {number} execution in {:.2} ms",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        let repeatable = !engine.read_automatic_seed();
        let timestamp = auxiliary_cache::Timestamp::of(&engine);
        dependency =
            repeatable.then(|| dependency.map_or(timestamp, |earlier| earlier.combine(timestamp)));
        if !repeatable {
            results = None;
        }
        if let Some(init) = &initialized {
            job.diagnostics += init.diagnostics;
            if number == 1 {
                super::report_project_diagnostics(&init.map, None);
            }
        }
        let mut stable = true;
        if let Some(passes) = &passes {
            if job.diagnostics != 0 {
                drop(engine);
                config.diagnostics(provider, &job.map, None);
                return Err(format!(
                    "pass {number} reported TeX errors, preserving previous outputs"
                )
                .into());
            }
            job.map.generated_files = passes.effective(&job.map.generated_files);
            stable = passes.stable(number, &job.map.generated_files)?;
        }
        let remaining = if !stable && repeatable && recorded && !caching {
            journal
                .remaining()
                .filter(|inputs| inputs.may_match(&job.map.generated_files))
        } else {
            None
        };
        let mut render_started = timings.then(std::time::Instant::now);
        let mut prepared = (stable || remaining.is_some()).then(|| match &config.target {
            Target::Dvi => Prerendered::Dvi(job.render_dvi(&engine)),
            Target::Pdf(paint) => Prerendered::Pdf(paint, job.prepare_render_data(&engine)),
        });
        if stable {
            // The last pass ends the process. Walking every macro and font to
            // free them would only delay the output.
            std::mem::forget(engine);
        } else {
            _images = engine.loaded_raster_images();
            drop(engine);
        }
        rehearsals = None;
        Cache::settle(&mut cache, history);
        if !stable && let Some(passes) = &mut passes {
            if forecasts.is_some() {
                produced.push(job.map.generated_files.clone());
            }
            let binary_sources = job.map.binary_sources.len();
            let initialization = include_initialization(&mut job.map, initialized.as_ref());
            if let Some(entry) = &mut cache
                && (!repeatable
                    || trace
                        .bytes()
                        .and_then(|bytes| entry.intermediate(&bytes, &job.map, timestamp))
                        .is_none())
            {
                cache = None;
            }
            let mut next = passes.advance(&files, &mut job.map, &config.output, initialization)?;
            started = timings.then(std::time::Instant::now);
            resume = preamble
                .as_ref()
                .is_some_and(|(_, inputs)| inputs.matches(&mut next));
            // TeX is deterministic given these answers, the job clock and the
            // explicit random seed. Equal answers make the next pass this one.
            let repeated = (resume || preamble.is_none())
                && remaining.is_some_and(|inputs| inputs.matches(&mut next));
            next_pass = Some(next);
            if repeated {
                number += 1;
                job.map.binary_sources.truncate(binary_sources);
                job.map.generated_files = passes.effective(&[]);
                render_started = timings.then(std::time::Instant::now);
                if let Some(started) = started {
                    eprintln!(
                        "Pass {number} repeats pass {}, inputs validated in {:.2} ms",
                        number - 1,
                        started.elapsed().as_secs_f64() * 1000.
                    );
                }
            } else {
                prepared = None;
            }
        }
        let Some(prepared) = prepared else {
            continue;
        };
        let provider = next_pass.as_mut().unwrap_or(&mut files);
        if let Some(passes) = &passes {
            passes.report()?;
        }
        let (bytes, font_summary) = match prepared {
            Prerendered::Dvi(dvi) => {
                let dvi = match dvi {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        config.diagnostics(provider, &job.map, Some(&error));
                        return Ok(ExitCode::FAILURE);
                    }
                };
                config.diagnostics(provider, &job.map, None);
                (dvi, String::new())
            }
            Prerendered::Pdf(paint, render_data) => {
                let render_data = match render_data {
                    Ok(data) => data,
                    Err(error) => {
                        config.diagnostics(provider, &job.map, Some(&error));
                        return Ok(ExitCode::FAILURE);
                    }
                };
                let painted = paint_source(
                    &mut job,
                    &render_data,
                    paint,
                    provider,
                    |files, map, resource, limit| trace.pdf(files, map, resource, limit),
                );
                config.diagnostics(provider, &job.map, None);
                let painted = match painted {
                    Ok(painted) => painted,
                    Err(SourcePaintError::Pdf {
                        message,
                        origin: Some(origin),
                    }) => {
                        super::report_messages(
                            &job.map,
                            [(&job.map.error(origin, message), "error")],
                            (!config.verbose).then_some(&*provider),
                        );
                        return Ok(ExitCode::FAILURE);
                    }
                    Err(
                        SourcePaintError::Font(message) | SourcePaintError::Pdf { message, .. },
                    ) => {
                        return Err(message.into());
                    }
                };
                (
                    painted.pdf,
                    format!("{} mapped font instance(s), ", painted.mapped_fonts),
                )
            }
        };
        let initialization = include_initialization(&mut job.map, initialized.as_ref());
        let outputs = if let Some(passes) = &mut passes {
            passes.validate(&job.map, &config.output, initialization)?
        } else {
            super::native_format::validate_outputs(
                &job.map,
                &config.output,
                &config.trees,
                initialization,
            )?
        };
        super::publish_outputs(
            outputs,
            &job.map,
            Some(latech_host::PrimaryOutput::Last(&bytes)),
        )?;
        if repeatable && let (Some(cache), Some(passes)) = (cache, passes.as_ref()) {
            let start = timings.then(std::time::Instant::now);
            if let (Some((state, _)), Some(init)) = (&preamble, &initialized) {
                cache.save_checkpoint(state, init, timings);
            }
            if cache
                .save(number, trace, passes, &job.map, timestamp)
                .is_some()
                && let Some(start) = start
            {
                eprintln!(
                    "Build cache saved in {:.2} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
            }
        }
        let code = finish(
            &config,
            &job,
            number,
            passes.is_some(),
            bytes.len(),
            &font_summary,
            render_started.zip(build_started),
        )?;
        if job.diagnostics == 0
            && repeatable
            && let Some(forecasts) = &forecasts
        {
            forecasts.save(&produced);
        }
        if job.diagnostics == 0
            && let (Some(results), Some(init), Some(dependency)) =
                (results, &initialized, dependency)
        {
            results.save(
                &config,
                &paths,
                stock.as_ref(),
                init,
                dependency,
                &bytes,
                timings,
            );
        }
        // As above, leave these large graphs to process exit.
        std::mem::forget((job, preamble, initialized));
        return Ok(code);
    }
}

fn finish(
    config: &Config,
    job: &latech_pdf::SourceExecution,
    number: usize,
    multiple: bool,
    byte_len: usize,
    font_summary: &str,
    timings: Option<(std::time::Instant, std::time::Instant)>,
) -> Result<ExitCode, Box<dyn Error>> {
    if let Some((render, build)) = timings {
        eprintln!(
            "Render and publish in {:.2} ms, build total {:.2} ms",
            render.elapsed().as_secs_f64() * 1000.,
            build.elapsed().as_secs_f64() * 1000.
        );
    }
    if config.build && !config.verbose {
        let pages = job.pages.pages().len();
        crate::transcript::output_line(format_args!(
            "Wrote {} ({} {}, {} {}).",
            config.output.display(),
            pages,
            if pages == 1 { "page" } else { "pages" },
            number,
            if number == 1 { "pass" } else { "passes" }
        ));
    } else {
        if multiple {
            let unit = if number == 1 { "pass" } else { "passes" };
            println!("Auxiliary files stable after {number} {unit}.");
        }
        println!(
            "Compiled {} executed source page(s) to {} ({} bytes; {font_summary}{} paragraph(s), {} line(s), {} generated file(s))",
            job.pages.pages().len(),
            config.output.display(),
            byte_len,
            job.paragraphs.paragraphs,
            job.paragraphs.lines,
            job.map.generated_files.len()
        );
    }
    Ok(if job.diagnostics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
