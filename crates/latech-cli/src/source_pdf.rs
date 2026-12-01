//! Host policy and publication for real source-profile shipout PDFs.
use latech_core::{
    BinarySource, InputProvider, ProjectError, ShippedItem, SourceMap, TexEngine, TexFontSnapshot,
    TexFontSource, TexInputMode, TexTokenKind, Type1Encoding, Type1Font,
    glyph_name_to_unicode_strict, glyph_name_to_unicode_zapf_strict, parse_type1_encoding,
};
use latech_host::{LocalFiles, TexLiveTree};
use latech_pdf::{
    DvipsBackend, SourceGlyphMapping, SourcePdfOptions, SourcePdfPages, SourceType1Font,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

mod font_map;

const HELP: &str = "Usage: latech source-pdf <job.tex> [-o output.pdf] [--init init.tex | --format saved.ltf] [--input-mode unicode|classic-bytes] [-I directory] [--texmf-tree directory] [--font-map tex-name=font.pfb] [--dvips-map file.map] [--encoding tex-name=font.enc] [--unicode-map tex-name=glyphlist.txt] [--backend dvips] [--ps-header name=path] [--managed-output path] [--max-tokens count] [--paper-sp width height] [--offset-sp x y]\nSource execution and real shipouts; font-program bindings are explicit. --dvips-map reads supplied PFB and literal ReEncodeFont records for otherwise unbound TFM names. --format restores an explicitly selected native snapshot for this engine revision; it is exclusive with --init and inherits its saved input mode. Search roots and output grants are supplied by the current command. Input defaults to Unicode scalars; classic-bytes passes physical UTF-8 bytes through TeX catcodes. Source files must still be valid UTF-8. --texmf-tree parses directory/ls-R once for init and job: local/-I roots precede ordered trees, text searches tex/latex then tex/generic, and TFM metrics search fonts/tfm. Equal-tier collisions require disambiguation; database names match exactly. This bounded LaTeX policy does not read kpathsea configuration, scan directories, or discover graphics/font programs. The optional bounded dvips backend executes supplied tex.pro and discovered header programs, then actual page/paint procedures; tex.pro requires an explicit --ps-header capability. General PostScript fonts, IO and other special forms are unsupported. Unimplemented executed operations fail before PDF/AUX publication. See docs/SOURCE-PDF.md.\n";

struct Config {
    input: PathBuf,
    output: PathBuf,
    init: Option<PathBuf>,
    format: Option<PathBuf>,
    input_mode: Option<TexInputMode>,
    roots: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
    fonts: BTreeMap<String, String>,
    dvips_maps: Vec<String>,
    encodings: BTreeMap<String, String>,
    unicode: BTreeMap<String, String>,
    ps_headers: BTreeMap<String, String>,
    dvips: bool,
    managed: Vec<PathBuf>,
    budget: Option<usize>,
    paper: SourcePdfOptions,
}

fn assignment(value: OsString, map: &mut BTreeMap<String, String>) -> Result<(), Box<dyn Error>> {
    let value = value.to_str().ok_or("font mapping must be UTF-8")?;
    let (key, path) = value
        .split_once('=')
        .ok_or("mapping requires tex-name=path")?;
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
            roots: Vec::new(),
            trees: Vec::new(),
            fonts: BTreeMap::new(),
            dvips_maps: Vec::new(),
            encodings: BTreeMap::new(),
            unicode: BTreeMap::new(),
            ps_headers: BTreeMap::new(),
            dvips: false,
            managed: Vec::new(),
            budget: None,
            paper: SourcePdfOptions::default(),
        };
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
                    &mut value.fonts,
                )?,
                Some("--dvips-map") => {
                    if value.dvips_maps.len() == 16 {
                        return Err("at most 16 dvips map files may be supplied".into());
                    }
                    value.dvips_maps.push(
                        args.next()
                            .ok_or("--dvips-map requires a map filename")?
                            .to_str()
                            .ok_or("dvips map filename is not UTF-8")?
                            .to_owned(),
                    );
                }
                Some("--encoding") => assignment(
                    args.next().ok_or("--encoding requires a mapping")?,
                    &mut value.encodings,
                )?,
                Some("--unicode-map") => assignment(
                    args.next().ok_or("--unicode-map requires a mapping")?,
                    &mut value.unicode,
                )?,
                Some("--backend") if !value.dvips => {
                    if args.next().as_deref() != Some(std::ffi::OsStr::new("dvips")) {
                        return Err(
                            "--backend supports only the explicit bounded dvips backend".into()
                        );
                    }
                    value.dvips = true;
                }
                Some("--ps-header") => assignment(
                    args.next().ok_or("--ps-header requires name=path")?,
                    &mut value.ps_headers,
                )?,
                Some("--managed-output") if value.managed.len() < 256 => {
                    value.managed.push(PathBuf::from(
                        args.next().ok_or("--managed-output requires a path")?,
                    ));
                }
                Some("--max-tokens") if value.budget.is_none() => {
                    let text = args.next().ok_or("--max-tokens requires a count")?;
                    value.budget = Some(text.to_str().ok_or("token count must be UTF-8")?.parse()?);
                }
                Some("--paper-sp") if !paper_seen => {
                    let width = args.next().ok_or("--paper-sp requires width and height")?;
                    let height = args.next().ok_or("--paper-sp requires width and height")?;
                    value.paper.page_width_sp =
                        width.to_str().ok_or("paper width must be UTF-8")?.parse()?;
                    value.paper.page_height_sp = height
                        .to_str()
                        .ok_or("paper height must be UTF-8")?
                        .parse()?;
                    paper_seen = true;
                }
                Some("--offset-sp") if !offset_seen => {
                    let x = args.next().ok_or("--offset-sp requires x and y")?;
                    let y = args.next().ok_or("--offset-sp requires x and y")?;
                    value.paper.offset_x_sp = x.to_str().ok_or("offset must be UTF-8")?.parse()?;
                    value.paper.offset_y_sp = y.to_str().ok_or("offset must be UTF-8")?.parse()?;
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
        if !value.dvips && !value.ps_headers.is_empty() {
            return Err("--ps-header requires --backend dvips".into());
        }
        Ok(value)
    }
}

struct Executed {
    pages: SourcePdfPages,
    fonts: BTreeMap<u16, TexFontSnapshot>,
    needed: BTreeMap<u16, BTreeSet<char>>,
    map: SourceMap,
    diagnostics: usize,
    paragraphs: latech_core::ParagraphStatistics,
}

fn execute(engine: &mut TexEngine<'_>) -> Result<Executed, ProjectError> {
    let result = (|| {
        while let Some(token) = engine.next()? {
            if !super::initialization_output_allowed(engine, token.kind) {
                let description = match token.kind {
                    TexTokenKind::Control(id) => format!("control sequence \\{}", engine.name(id)),
                    kind => format!("{kind:?}"),
                };
                return Err(engine.source_map().error(
                    token.origin,
                    format!("source PDF execution left unsupported document output: {description}"),
                ));
            }
        }
        let mut pages = SourcePdfPages::new(engine.take_shipped_pages());
        let mut needed = BTreeMap::<u16, BTreeSet<char>>::new();
        for page_index in 0..pages.pages().len() {
            let items = pages
                .display_list(page_index)
                .map_err(|error| engine.source_map().error(error.origin, error.message))?;
            for item in items.iter() {
                if let ShippedItem::Glyph {
                    font,
                    character,
                    components,
                    ..
                } = item
                {
                    let chars = needed.entry(*font).or_default();
                    chars.insert(*character);
                    if let Some(parts) = components {
                        chars.extend(parts.iter().map(|part| part.character));
                    }
                }
            }
        }
        let mut fonts = BTreeMap::new();
        for &id in needed.keys() {
            let font = engine.font_snapshot(id).ok_or_else(|| {
                engine.source_map().error(
                    engine.source_map().main_origin(),
                    format!("shipout references unknown font ID {id}"),
                )
            })?;
            fonts.insert(id, font);
        }
        Ok((pages, fonts, needed))
    })();
    match result {
        Ok((pages, fonts, needed)) => Ok(Executed {
            pages,
            fonts,
            needed,
            diagnostics: engine.diagnostic_count(),
            paragraphs: engine.paragraph_statistics(),
            map: engine.take_source_map(),
        }),
        Err(error) => Err(ProjectError {
            error,
            source_map: Box::new(engine.take_source_map()),
        }),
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
        config.input_mode,
    )?;
    for generated in &captured.map.generated_files {
        files.manage_output(Path::new(&generated.path))?;
        files.overlay(Path::new(&generated.path), generated.text.as_str())?;
    }
    Ok(Some(Initialized {
        format: captured.format,
        map: captured.map,
        diagnostics: captured.diagnostics,
        format_input: None,
    }))
}

fn read_binary(
    files: &mut LocalFiles,
    map: &mut SourceMap,
    requested: &str,
) -> Result<latech_core::BinaryInputSource, Box<dyn Error>> {
    let main = map
        .main_source()
        .ok_or("job source map has no main input")?;
    let loaded = files.load_binary(&main.path, requested)?;
    let existing = map
        .binary_sources
        .iter()
        .position(|source| same_path(&source.path, &loaded.path));
    let used = map
        .binary_sources
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != existing && !map.metadata_sources.contains(index))
        .try_fold(0usize, |used, (_, source)| {
            used.checked_add(source.byte_len)
                .ok_or("source PDF binary dependency size overflow")
        })?;
    if loaded.data.len() > (256 * 1024 * 1024usize).saturating_sub(used) {
        return Err("source PDF binary dependencies exceed the 256 MiB job budget".into());
    }
    if let Some(index) = existing {
        // A prior metadata probe must not grant replacement capability to real
        // font/encoding bytes subsequently used for painting.
        map.binary_sources[index].byte_len = loaded.data.len();
        map.metadata_sources.retain(|&source| source != index);
        map.managed_metadata_sources
            .retain(|&source| source != index);
    } else {
        map.binary_sources.push(BinarySource {
            path: loaded.path.clone(),
            byte_len: loaded.data.len(),
            loaded_from: map.main_origin(),
        });
    }
    Ok(loaded)
}

fn same_path(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn unicode_overrides(bytes: &[u8]) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let text = std::str::from_utf8(bytes)?;
    let mut values = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, codes) = line
            .split_once(';')
            .ok_or_else(|| format!("Unicode map line {} requires glyph;HEX HEX", index + 1))?;
        let name = name.trim();
        if name.is_empty() || name.len() > 1024 || values.len() == 65_536 {
            return Err("Unicode map name or entry limit exceeded".into());
        }
        let mut value = String::new();
        for code in codes.split_whitespace() {
            let scalar = u32::from_str_radix(code, 16)?;
            value.push(char::from_u32(scalar).ok_or("Unicode map contains an invalid scalar")?);
            if value.len() > 1024 {
                return Err("Unicode map sequence exceeds 1024 UTF-8 bytes".into());
            }
        }
        if value.is_empty() || values.insert(name.to_owned(), value).is_some() {
            return Err("Unicode map requires nonempty text and unique glyph names".into());
        }
    }
    Ok(values)
}

struct PaintFont {
    id: u16,
    program: Rc<Type1Font>,
    glyphs: BTreeMap<char, SourceGlyphMapping>,
}

fn binding<'a>(map: &'a BTreeMap<String, String>, font: &TexFontSnapshot) -> Option<&'a str> {
    map.get(&format!("@{}", font.id))
        .or_else(|| match &font.source {
            TexFontSource::Metric { path, .. } => map.get(path),
            _ => None,
        })
        .or_else(|| map.get(&font.name))
        .map(String::as_str)
}

fn paint_fonts(
    config: &Config,
    job: &mut Executed,
    files: &mut LocalFiles,
) -> Result<Vec<PaintFont>, Box<dyn Error>> {
    let mut maps = font_map::FontMaps::default();
    for requested in &config.dvips_maps {
        maps.add(read_binary(files, &mut job.map, requested)?)?;
    }
    let mut programs = BTreeMap::<String, Rc<Type1Font>>::new();
    let mut fonts = Vec::new();
    for (&id, needed) in &job.needed {
        let snapshot = &job.fonts[&id];
        if !matches!(snapshot.source, TexFontSource::Metric { .. }) {
            return Err(format!(
                "source PDF font {id} ({:?}) requires a supported explicit metric/Type1 binding",
                snapshot.name
            )
            .into());
        }
        // An explicit program binding retains its complete existing policy,
        // including intrinsic encoding unless --encoding overrides it. Maps
        // only fill fonts for which no explicit program was supplied.
        let explicit = binding(&config.fonts, snapshot);
        let mapped = if explicit.is_none() {
            maps.select(&snapshot.name)?
        } else {
            None
        };
        let requested = explicit.or_else(|| mapped.as_ref().map(|entry| entry.program)).ok_or_else(|| format!(
            "source font {id} ({:?}) has metrics but no visual program; supply --font-map {}=font.pfb or a matching --dvips-map entry",
            snapshot.name, snapshot.name))?;
        let bytes = read_binary(files, &mut job.map, requested).map_err(|error| {
            mapped
                .as_ref()
                .map_or_else(|| error.to_string(), |entry| entry.error(&error))
        })?;
        let font = if let Some(font) = programs.get(&bytes.path) {
            Rc::clone(font)
        } else {
            let font = Rc::new(Type1Font::parse_pfb(&bytes.data)?);
            programs.insert(bytes.path, Rc::clone(&font));
            font
        };
        if let Some(entry) = &mapped {
            entry.verify_font_name(font.postscript_name())?;
        }
        let encoding = if let Some(requested) = binding(&config.encodings, snapshot) {
            let bytes = read_binary(files, &mut job.map, requested)?;
            parse_type1_encoding(std::str::from_utf8(&bytes.data)?)?
        } else if let Some(entry) = mapped.as_ref().filter(|entry| entry.encoding.is_some()) {
            let vector = entry.encoding.as_ref().expect("filtered mapped encoding");
            let bytes = read_binary(files, &mut job.map, vector.file)
                .map_err(|error| entry.error(error))?;
            entry.parse_encoding(std::str::from_utf8(&bytes.data)?)?
        } else {
            font.encoding().clone()
        };
        if let Type1Encoding::Unknown(reason) = &encoding {
            return Err(format!(
                "font {:?} needs an explicit supported encoding: {reason}",
                snapshot.name
            )
            .into());
        }
        let overrides = if let Some(requested) = binding(&config.unicode, snapshot) {
            let bytes = read_binary(files, &mut job.map, requested)?;
            unicode_overrides(&bytes.data)?
        } else {
            BTreeMap::new()
        };
        let mut glyphs = BTreeMap::new();
        for &character in needed {
            let code = u8::try_from(character as u32)
                .map_err(|_| "TFM source characters must be font-local bytes")?;
            let name = encoding
                .glyph_name(code)
                .ok_or("font encoding cannot resolve source byte")?;
            if name == ".notdef" {
                return Err(
                    format!("font {:?} has no glyph for TeX slot {code}", snapshot.name).into(),
                );
            }
            let unicode = overrides.get(name).cloned().or_else(|| {
                if font.postscript_name() == "ZapfDingbats" {
                    glyph_name_to_unicode_zapf_strict(name)
                } else {
                    glyph_name_to_unicode_strict(name)
                }
            }).ok_or_else(|| format!(
                "font {:?}, glyph {name:?}: Unicode mapping is unavailable; supply --unicode-map {}=glyphlist.txt",
                snapshot.name, snapshot.name))?;
            glyphs.insert(
                character,
                SourceGlyphMapping {
                    glyph_name: name.to_owned(),
                    unicode,
                },
            );
        }
        fonts.push(PaintFont {
            id,
            program: font,
            glyphs,
        });
    }
    Ok(fonts)
}

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let input = args.next().ok_or(HELP)?;
    if input == "--help" || input == "-h" {
        print!("{HELP}");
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
    let source = super::native_format::read_source(&config.input)?;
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
    let mut job = {
        let mut engine = if let Some(init) = &initialized {
            match init.format.start_job_with_provider(
                &source,
                &config.input.to_string_lossy(),
                &mut files,
            ) {
                Ok(engine) => engine,
                Err(error) => {
                    super::report_project_error(init.format.source_map(), &error);
                    return Ok(ExitCode::FAILURE);
                }
            }
        } else {
            TexEngine::initialization_with_provider(
                &source,
                &config.input.to_string_lossy(),
                &mut files,
            )
        };
        if let Some(mode) = config.input_mode {
            engine.set_input_mode(mode)?;
        }
        if let Some(budget) = config.budget {
            engine.set_execution_token_budget(budget)?;
        }
        engine.enable_source_typesetting()?;
        match execute(&mut engine) {
            Ok(value) => value,
            Err(error) => {
                report(&error);
                return Ok(ExitCode::FAILURE);
            }
        }
    };
    let first_initialization_output = job.map.generated_files.len();
    if let Some(init) = &initialized {
        let init_map = &init.map;
        job.diagnostics += init.diagnostics;
        super::report_project_diagnostics(init_map, None);
        for generated in &init_map.generated_files {
            for (index, source) in job.map.sources.iter().enumerate() {
                if index > job.map.main_source
                    && same_path(&source.path, &generated.path)
                    && source.text.as_ref() == generated.text
                    && !job.map.generated_sources.contains(&index)
                {
                    job.map.generated_sources.push(index);
                }
            }
            if !job
                .map
                .generated_files
                .iter()
                .any(|file| same_path(&file.path, &generated.path))
            {
                job.map.generated_files.push(generated.clone());
            }
        }
    }
    super::report_project_diagnostics(&job.map, None);
    if job.pages.pages().is_empty() {
        return Err("source execution produced no shipped pages".into());
    }
    let fonts = paint_fonts(&config, &mut job, &mut files)?;
    let borrowed: Vec<_> = fonts
        .iter()
        .map(|font| SourceType1Font {
            id: font.id,
            font: &font.program,
            glyphs: &font.glyphs,
        })
        .collect();
    let pdf = if config.dvips {
        let (result, origin) = {
            let map = &mut job.map;
            let mut backend = DvipsBackend::new(|name: &str| {
                let requested = config.ps_headers.get(name).ok_or_else(|| {
                    format!(
                        "no explicit PostScript resource capability; supply --ps-header {name}=path"
                    )
                })?;
                let parent = &map
                    .main_source()
                    .ok_or("job source map has no main input")?
                    .path;
                if files
                    .file_size(parent, requested)?
                    .is_some_and(|info| info.byte_len > 4 * 1024 * 1024)
                {
                    return Err("PostScript resource exceeds 4 MiB".into());
                }
                let loaded = read_binary(&mut files, map, requested).map_err(|e| e.to_string())?;
                Ok(loaded.data.to_vec())
            });
            let result = job
                .pages
                .render_with_specials(&borrowed, config.paper, &mut backend);
            (result, backend.failure_origin())
        };
        match result {
            Ok(pdf) => pdf,
            Err(message) => {
                if let Some(origin) = origin {
                    super::report_project_error(&job.map, &job.map.error(origin, message));
                    return Ok(ExitCode::FAILURE);
                }
                return Err(message.into());
            }
        }
    } else {
        job.pages.render(&borrowed, config.paper)?
    };
    // The native snapshot has its own bounded read budget. Record its actual
    // byte dependency after painting so it cannot consume the ordinary font
    // and PostScript resource budget or acquire a metadata replacement grant.
    if let Some((path, byte_len)) = initialized
        .as_ref()
        .and_then(|init| init.format_input.as_ref())
    {
        job.map.binary_sources.push(BinarySource {
            path: path.clone(),
            byte_len: *byte_len,
            loaded_from: job.map.main_origin(),
        });
    }
    let initialization = initialized
        .as_ref()
        .filter(|init| init.format_input.is_none())
        .map(|init| (&init.map, first_initialization_output));
    super::native_format::validate_outputs(
        &job.map,
        &config.output,
        &config.trees,
        initialization,
    )?;
    latech_host::write_generated_files(&job.map)?;
    latech_host::write_output(&config.output, &pdf)?;
    println!(
        "Compiled {} executed source page(s) to {} ({} bytes; {} mapped Type1 font instance(s), {} paragraph(s), {} line(s), {} generated file(s))",
        job.pages.pages().len(),
        config.output.display(),
        pdf.len(),
        fonts.len(),
        job.paragraphs.paragraphs,
        job.paragraphs.lines,
        job.map.generated_files.len()
    );
    Ok(if job.diagnostics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
