//! Host policy and publication for real source-profile shipout PDFs.
use latech_core::{
    BinarySource, ProjectError, SourceMap, TexEngine, TexInputMode, TexInteractionMode,
};
use latech_host::{LocalFiles, TexLiveTree};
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

mod passes;
use passes::Passes;

const HELP: &str = "Usage: latech source-pdf <job.tex> [-o output.pdf] [--init init.tex | --format saved.ltf] [--pdftex-compat] [--input-mode unicode|classic-bytes] [-I directory] [--texmf-tree directory] [--font-map tex-name=font.pfb] [--dvips-map file.map] [--encoding tex-name=font.enc] [--unicode-map tex-name=glyphlist.txt] [--backend dvips] [--ps-header name=path] [--eps name=path] [--managed-output path] [--rerun] [--max-passes count] [--bibtex] [--max-tokens count] [--paper-sp width height] [--offset-sp x y]\n\
--rerun repeats TeX in memory until generated files stabilize. --max-passes (2 through 16, default 6) and --bibtex (native BibTeX on the job AUX) each imply --rerun. Grant replaceable auxiliary inputs with --managed-output. Only a stable, error-free job publishes files.\n\
--format restores a compatible native snapshot and inherits its input mode. Use either --format or --init. Input defaults to Unicode scalars. --pdftex-compat selects classic-byte input and pdfTeX compatibility metadata for fresh source jobs and --init. classic-bytes passes physical bytes through TeX catcodes, including non-UTF-8 input. Supply search roots and output grants for each job.\n\
--texmf-tree parses directory/ls-R once for init and job. Local and -I roots precede ordered trees for TeX source and metrics. Database names match exactly. Equal-tier collisions require disambiguation.\n\
Font bindings use --font-map first, then matching --dvips-map records, then the indexed pdftex.map (native) or psfonts.map (dvips). Supply both the tree with the generated map (usually texmf-var) and the tree with the fonts and encodings (usually texmf-dist). Supported map records specify PFB programs and literal ReEncodeFont vectors.\n\
The optional dvips backend loads exact --ps-header grants before looking up .pro files under the indexed dvips subtree. --eps grants a named ASCII vector EPS file to a dvips PSfile special. A bare PSfile can include the final staged contents of a file granted with --managed-output. Unimplemented operations fail before PDF or AUX publication. See docs/SOURCE-PDF.md.\n";

struct Config {
    input: PathBuf,
    output: PathBuf,
    init: Option<PathBuf>,
    format: Option<PathBuf>,
    input_mode: Option<TexInputMode>,
    pdftex_compat: bool,
    roots: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
    paint: SourcePaintOptions,
    managed: Vec<PathBuf>,
    budget: Option<usize>,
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
        input: OsString,
        mut args: impl Iterator<Item = OsString>,
    ) -> Result<Self, Box<dyn Error>> {
        let input = PathBuf::from(input);
        let mut value = Self {
            output: input.with_extension("pdf"),
            input,
            init: None,
            format: None,
            input_mode: None,
            pdftex_compat: false,
            roots: Vec::new(),
            trees: Vec::new(),
            paint: SourcePaintOptions::default(),
            managed: Vec::new(),
            budget: None,
            interaction: None,
            passes: passes::Options::default(),
        };
        let mut ps_headers = BTreeMap::new();
        let mut eps = BTreeMap::new();
        let mut dvips = false;
        let mut output_seen = false;
        let mut paper_seen = false;
        let mut offset_seen = false;
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("-o") if !output_seen => {
                    value.output = PathBuf::from(args.next().ok_or("-o requires an output path")?);
                    output_seen = true;
                }
                Some("--init") if value.init.is_none() => {
                    value.init = Some(PathBuf::from(
                        args.next().ok_or("--init requires a source path")?,
                    ));
                }
                Some("--format") if value.format.is_none() => {
                    value.format = Some(PathBuf::from(
                        args.next()
                            .ok_or("--format requires a native snapshot path")?,
                    ));
                }
                Some("--pdftex-compat") if !value.pdftex_compat => value.pdftex_compat = true,
                Some("--input-mode") if value.input_mode.is_none() => {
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
                Some("-I" | "--include-directory") if value.roots.len() < 64 => {
                    let path = fs::canonicalize(args.next().ok_or("-I requires a directory")?)?;
                    if !path.is_dir() {
                        return Err("-I requires a directory".into());
                    }
                    value.roots.push(path);
                }
                Some("--texmf-tree") if value.trees.len() < 16 => {
                    let directory = fs::canonicalize(PathBuf::from(
                        args.next()
                            .ok_or("--texmf-tree requires a directory containing ls-R")?,
                    ))?;
                    if !value.trees.iter().any(|tree| tree.root() == directory) {
                        value
                            .trees
                            .push(Rc::new(TexLiveTree::from_directory(&directory)?));
                    }
                }
                Some("--font-map") => assignment(
                    args.next().ok_or("--font-map requires a mapping")?,
                    &mut value.paint.font_map,
                )?,
                Some("--dvips-map") => {
                    if value.paint.dvips_maps.len() == 16 {
                        return Err("at most 16 dvips map files may be supplied".into());
                    }
                    value.paint.dvips_maps.push(
                        args.next()
                            .ok_or("--dvips-map requires a map filename")?
                            .to_str()
                            .ok_or("dvips map filename is not UTF-8")?
                            .to_owned(),
                    );
                }
                Some("--encoding") => assignment(
                    args.next().ok_or("--encoding requires a mapping")?,
                    &mut value.paint.encodings,
                )?,
                Some("--unicode-map") => assignment(
                    args.next().ok_or("--unicode-map requires a mapping")?,
                    &mut value.paint.unicode_map,
                )?,
                Some("--backend") if !dvips => {
                    if args.next().as_deref() != Some(std::ffi::OsStr::new("dvips")) {
                        return Err(
                            "--backend supports only the explicit bounded dvips backend".into()
                        );
                    }
                    dvips = true;
                }
                Some("--ps-header") => assignment(
                    args.next().ok_or("--ps-header requires name=path")?,
                    &mut ps_headers,
                )?,
                Some("--eps") => {
                    assignment(args.next().ok_or("--eps requires name=path")?, &mut eps)?
                }
                Some("--managed-output") if value.managed.len() < 256 => {
                    value.managed.push(PathBuf::from(
                        args.next().ok_or("--managed-output requires a path")?,
                    ));
                }
                Some("--rerun") if !value.passes.rerun => value.passes.rerun = true,
                Some("--bibtex") if !value.passes.bibtex => value.passes.bibtex = true,
                Some("--max-passes") if value.passes.limit.is_none() => {
                    let count = args.next().ok_or("--max-passes requires a count")?;
                    value
                        .passes
                        .set_limit(count.to_str().ok_or("pass count must be UTF-8")?)?;
                }
                Some("--max-tokens") if value.budget.is_none() => {
                    let text = args.next().ok_or("--max-tokens requires a count")?;
                    value.budget = Some(text.to_str().ok_or("token count must be UTF-8")?.parse()?);
                }
                Some(option)
                    if option == "--interaction" || option.starts_with("--interaction=") =>
                {
                    super::parse_interaction_option(option, &mut args, &mut value.interaction)?;
                }
                Some("--paper-sp") if !paper_seen => {
                    let width = args.next().ok_or("--paper-sp requires width and height")?;
                    let height = args.next().ok_or("--paper-sp requires width and height")?;
                    value.paint.paper.page_width_sp =
                        Some(width.to_str().ok_or("paper width must be UTF-8")?.parse()?);
                    value.paint.paper.page_height_sp = Some(
                        height
                            .to_str()
                            .ok_or("paper height must be UTF-8")?
                            .parse()?,
                    );
                    paper_seen = true;
                }
                Some("--offset-sp") if !offset_seen => {
                    let x = args.next().ok_or("--offset-sp requires x and y")?;
                    let y = args.next().ok_or("--offset-sp requires x and y")?;
                    value.paint.paper.offset_x_sp =
                        x.to_str().ok_or("offset must be UTF-8")?.parse()?;
                    value.paint.paper.offset_y_sp =
                        y.to_str().ok_or("offset must be UTF-8")?.parse()?;
                    offset_seen = true;
                }
                _ => {
                    return Err(format!(
                        "unknown, repeated, or excessive source-pdf option: {option:?}\n{HELP}"
                    )
                    .into());
                }
            }
        }
        if value.init.is_some() && value.format.is_some() {
            return Err("--init and --format are mutually exclusive".into());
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
        if dvips {
            value.paint.backend = SourceBackend::Dvips {
                headers: ps_headers,
                eps,
            };
        } else if !ps_headers.is_empty() {
            return Err("--ps-header requires --backend dvips".into());
        } else if !eps.is_empty() {
            return Err("--eps requires --backend dvips".into());
        }
        Ok(value)
    }
}

fn report(error: &ProjectError) {
    super::report_project_diagnostics(&error.source_map, Some(&error.error));
}

struct Initialized {
    format: latech_core::TexFormat,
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
        if config
            .input_mode
            .is_some_and(|mode| mode != format.input_mode())
        {
            return Err("--input-mode conflicts with the native format's saved input mode".into());
        }
        return Ok(Some(Initialized {
            format,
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
        config.budget,
        config.input_mode.unwrap_or_default(),
        None,
        config.pdftex_compat,
    )?;
    for generated in &captured.map.generated_files {
        files.manage_initialization_output(Path::new(&generated.path))?;
        files.overlay(Path::new(&generated.path), generated.text.as_str())?;
    }
    Ok(Some(Initialized {
        format: captured.format,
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

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let input = args.next().ok_or(HELP)?;
    if input == "--help" || input == "-h" {
        print!("{HELP}{}", super::INTERACTION_HELP);
        return Ok(ExitCode::SUCCESS);
    }
    let mut config = Config::parse(input, args)?;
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
    for tree in &config.trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    for path in &config.managed {
        files.manage_output(&parent.join(path))?;
    }
    let initialized = initialize(&config, &mut files)?;
    let mode = initialized.as_ref().map_or_else(
        || config.input_mode.unwrap_or_default(),
        |init| init.format.input_mode(),
    );
    let source = match source {
        Some(source) => source,
        None => super::native_format::read_source_snapshot(&config.input, mode)?,
    };
    let mut passes = Passes::new(&config, &files)?;
    let mut next_pass = None;
    let mut number = 0;
    loop {
        number += 1;
        let provider = next_pass.as_mut().unwrap_or(&mut files);
        let mut engine = if let Some(init) = &initialized {
            match init.format.start_job_with_source(source.clone(), provider) {
                Ok(engine) => engine,
                Err(error) => {
                    super::report_project_error(init.format.source_map(), &error);
                    return Ok(ExitCode::FAILURE);
                }
            }
        } else {
            let mut engine = TexEngine::initialization_with_source(source.clone(), mode, provider)?;
            if config.pdftex_compat {
                engine.enable_pdftex_compatibility()?;
            }
            engine
        };
        if let Some(mode) = config.input_mode {
            engine.set_input_mode(mode)?;
        }
        if let Some(budget) = config.budget {
            engine.set_execution_token_budget(budget)?;
        }
        if let Some(mode) = config.interaction {
            engine.enable_error_recovery(mode)?;
        }
        engine.enable_source_typesetting()?;
        let mut job = match execute_source(&mut engine) {
            Ok(value) => value,
            Err(error) => {
                report(&error);
                return Ok(ExitCode::FAILURE);
            }
        };
        if let Some(init) = &initialized {
            job.diagnostics += init.diagnostics;
            if number == 1 {
                super::report_project_diagnostics(&init.map, None);
            }
        }
        if let Some(passes) = &mut passes {
            if job.diagnostics != 0 {
                super::report_project_diagnostics(&job.map, None);
                return Err(format!(
                    "pass {number} reported TeX errors, preserving previous outputs"
                )
                .into());
            }
            if !passes.stable(&job.map.generated_files) {
                drop(engine);
                let initialization = include_initialization(&mut job.map, initialized.as_ref());
                next_pass = Some(passes.advance(
                    number,
                    &files,
                    &mut job.map,
                    &config.output,
                    initialization,
                )?);
                continue;
            }
        }
        super::report_project_diagnostics(&job.map, None);
        let render_data = match job.prepare_render_data(&engine) {
            Ok(data) => data,
            Err(error) => {
                super::report_project_error(&job.map, &error);
                return Ok(ExitCode::FAILURE);
            }
        };
        drop(engine);
        let painted = match paint_source(
            &mut job,
            &render_data,
            &config.paint,
            provider,
            LocalFiles::read_pdf_resource,
        ) {
            Ok(painted) => painted,
            Err(SourcePaintError::Pdf {
                message,
                origin: Some(origin),
            }) => {
                super::report_project_error(&job.map, &job.map.error(origin, message));
                return Ok(ExitCode::FAILURE);
            }
            Err(SourcePaintError::Font(message) | SourcePaintError::Pdf { message, .. }) => {
                return Err(message.into());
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
            Some(latech_host::PrimaryOutput::Last(&painted.pdf)),
        )?;
        if passes.is_some() {
            let unit = if number == 1 { "pass" } else { "passes" };
            println!("Auxiliary files stable after {number} {unit}.");
        }
        println!(
            "Compiled {} executed source page(s) to {} ({} bytes; {} mapped Type1 font instance(s), {} paragraph(s), {} line(s), {} generated file(s))",
            job.pages.pages().len(),
            config.output.display(),
            painted.pdf.len(),
            painted.mapped_fonts,
            job.paragraphs.paragraphs,
            job.paragraphs.lines,
            job.map.generated_files.len()
        );
        return Ok(if job.diagnostics == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
}
