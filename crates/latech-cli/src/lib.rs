//! Native command-line interface shared by the stock `latech` binary and the
//! audited allocation observer.
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    hint::black_box,
    io::{self, BufWriter, Write},
    path::PathBuf,
    process::ExitCode,
    time::Instant,
};

use latech_core::{
    BUNDLED_FONT, CompileError, Font, Lexer, LineIndex, LintPolicy, MathFormat, MathOptions,
    RasterMathOptions, Severity, SourceMap, TexCodeLimits, TexEngine, TexInteractionMode,
    TexTokenKind, compile_with_provider, encode_png_rgba, lint, lint_with_provider, parse,
    render_math_format_with_font, render_math_raster_with_font,
};
use latech_host as files;
mod biber;
mod bibtex;
mod font_glyph;
mod font_input;
mod font_metrics;
mod native_format;
mod source;
mod texmf;
mod transcript;
mod type1_glyph;

const TYPE1_HELP: &str = "\nType 1 font inspection:\n  latech type1-glyph <font.pfb> <glyph-name> [-o output.png|output.svg] [--size pixels-per-em]\n  Native unhinted outlines/rasterization; names are font-local PostScript names.\n";
const SOURCE_HELP: &str = "\nExecuted source pages:\n  latech source-dvi <job.tex> [-o output.dvi] [--init init.tex | --format saved.ltf] [--code-limits native|tex82|etex] [-I directory] [--texlive-root directory] [--texmf-tree directory]\n  Classic DVI with TeX font references and raw specials. See latech source-dvi --help.\n  latech source-pdf <job.tex> [-o output.pdf] [--init init.tex | --format saved.ltf] [--code-limits native|tex82|etex] [-I directory] [--texlive-root directory] [--texmf-tree directory] [--font-map tex-name=font.pfb]\n  Real TeX box shipouts with embedded Type1 or PK bitmap fonts.\n  See latech source-pdf --help and docs/SOURCE-PDF.md for options and limits.\n";
const INTERACTION_HELP: &str = "\n--interaction=nonstopmode|scrollmode enables TeX error recovery. It can continue after a well-formed \\errmessage, an out-of-range value for \\mathchar, \\mathchardef, or \\font ... scaled, a missing register index in a shorthand definition or \\setbox, a missing integer in an assignment or after \\penalty, \\number, or \\romannumeral, an improper alphabetic constant, an invalid operand for \\the or \\showthe, a glue order above filll, a standalone last-item query, a missing or out-of-range stream number, a missing `to` after \\read, an outer command or unbalanced EOF in a numbered read, unbalanced braces in a write expansion, an invalid arithmetic target, an unbalanced output routine, an output loop, an oversized page at shipout, a stray parameter character, an extra closing brace in a macro argument, an invalid insertion class, a missing opening brace after \\insert or \\vadjust, a horizontal box assigned to an insertion class, infinite shrink on an insertion skip, an occupied box 255 before page output or after an output routine, an out-of-range scanned dimension, a missing dimension number, an invalid dimension or glue unit, mixed normal and math glue, an ambiguous math fraction, insufficient math fonts, an invalid math font family number, a character with an undefined math font family, an extra closing brace at the outer level of a formula, an improper outer display alignment, an improper \\setbox or missing $$ after a display alignment, a missing math shift during typesetting or after a display, leaders without a suitable skip, vertical commands in restricted horizontal boxes, a missing to or horizontal box in \\vsplit, infinite shrink on current-page glue, \\eqno or \\leqno outside math, a missing math delimiter or group terminator, a malformed alignment template, an extra alignment tab, an invalid assignment prefix or definition target, an oversized integer literal, a multiplication or division error in register arithmetic, a missing font identifier, an invalid removal from the outer page, an out-of-range \\spacefactor, an undefined source control, an invalid input character, incorrect macro parameter numbering, a paragraph ending in a non-long argument, a forbidden outer token in a macro definition, argument, skipped branch, alignment preamble or token register assignment, a missing comparison operator, an extra conditional delimiter, a missing or extra \\endcsname, an invalid \\fontdimen index, a negative \\prevgraf, a missing box or message opening brace, a misplaced alignment token, an extra group closer, a missing math field brace, a double script, an improper discretionary list, an illegal math discretionary, an unmatched outer \\right or \\middle, infinite paragraph glue shrinkage, an invalid TeX font at-size, or a missing or malformed TeX font metric. During initex it can also continue after a bad token, nonletter, duplicate, or late load for \\patterns. The 100-error limit resets after each completed paragraph. A job that reports an error exits nonzero. Applies to expand, initex, make-format, run-format, source-pdf, and source-dvi jobs.\n";

#[derive(Clone, Copy, Default)]
struct ExecutionLimits {
    tokens: Option<usize>,
    codes: Option<TexCodeLimits>,
}

impl ExecutionLimits {
    fn parse_codes(&mut self, value: Option<OsString>) -> Result<(), &'static str> {
        if self.codes.is_some() {
            return Err("--code-limits may be given once");
        }
        self.codes = Some(match value.as_deref().and_then(|value| value.to_str()) {
            Some("native") => TexCodeLimits::Native,
            Some("tex82") => TexCodeLimits::Tex82,
            Some("etex") => TexCodeLimits::Etex,
            _ => return Err("--code-limits requires native, tex82 or etex"),
        });
        Ok(())
    }

    fn set_initial_codes(self, engine: &mut TexEngine<'_>) -> Result<(), &'static str> {
        if let Some(limits) = self.codes {
            engine.set_code_limits(limits)?;
        }
        Ok(())
    }

    fn check_format(self, format: &latech_core::TexFormat) -> Result<(), &'static str> {
        if self
            .codes
            .is_some_and(|limits| limits != format.code_limits())
        {
            return Err("--code-limits conflicts with the native format's saved code limits");
        }
        Ok(())
    }

    fn set_token_budget(self, engine: &mut TexEngine<'_>) -> Result<(), &'static str> {
        if let Some(budget) = self.tokens {
            engine.set_execution_token_budget(budget)?;
        }
        Ok(())
    }
}

pub(crate) fn apply_print_layout(engine: &mut TexEngine<'_>) -> Result<(), Box<dyn Error>> {
    if let Some(value) = env::var_os("max_print_line") {
        let width = value
            .to_str()
            .ok_or("max_print_line is not UTF-8")?
            .parse::<usize>()
            .map_err(|_| "max_print_line must be a positive integer")?;
        engine.set_max_print_line(width)?;
    }
    Ok(())
}

fn parse_interaction_option(
    option: &str,
    args: &mut impl Iterator<Item = OsString>,
    interaction: &mut Option<TexInteractionMode>,
) -> Result<(), &'static str> {
    if interaction.is_some() {
        return Err("--interaction may be given once");
    }
    let value = if let Some(value) = option.strip_prefix("--interaction=") {
        OsString::from(value)
    } else {
        args.next().ok_or("--interaction requires a mode")?
    };
    *interaction = Some(match value.to_str() {
        Some("nonstopmode") => TexInteractionMode::Nonstop,
        Some("scrollmode") => TexInteractionMode::Scroll,
        _ => return Err("--interaction expects nonstopmode or scrollmode"),
    });
    Ok(())
}

fn report_project_error(map: &SourceMap, error: &CompileError) {
    report_project_messages(map, std::iter::once((error, "error")));
}

fn report_project_diagnostics(map: &SourceMap, error: Option<&CompileError>) {
    report_project_messages(
        map,
        map.execution_diagnostics()
            .map(|(severity, diagnostic)| {
                let kind = match severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                };
                (diagnostic, kind)
            })
            .chain(error.map(|error| (error, "error"))),
    );
}
fn report_initialization_progress(engine: &TexEngine<'_>) {
    eprintln!(
        "Initialization execution: {} raw tokens (limit {}), {} provenance entries",
        engine.execution_token_count(),
        engine.execution_token_budget(),
        engine.source_map().expansions.len()
    );
    for (index, path, cursor, eof) in engine.read_stream_positions() {
        eprintln!("Read stream {index}: {path:?} cursor={cursor} eof={eof}");
    }
    let (patterns, nodes, exceptions) = engine.hyphenation_statistics();
    if patterns != 0 || exceptions != 0 {
        eprintln!(
            "Hyphenation storage: {patterns} nonzero patterns, {nodes} trie nodes, {exceptions} exceptions"
        );
    }
}
fn report_project_messages<'a>(
    map: &SourceMap,
    messages: impl IntoIterator<Item = (&'a CompileError, &'a str)>,
) {
    report_messages(map, messages, None);
}

fn report_messages<'a>(
    map: &SourceMap,
    messages: impl IntoIterator<Item = (&'a CompileError, &'a str)>,
    build: Option<&files::LocalFiles>,
) {
    let verbose = build.is_none();
    let relative_to = (!verbose).then(|| fs::canonicalize(".").ok()).flatten();
    // Cache only referenced snapshots for this batch. The immutable map keeps
    // SourceFile addresses stable; paths can name multiple generated snapshots.
    const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
    const MAX_INDEX_FILES: usize = 64;
    let mut indexes: Vec<(_, LineIndex<'_>)> = Vec::new();
    let mut index_bytes = 0;
    for (error, kind) in messages {
        for (span, label, message) in std::iter::once((error.span, kind, error.message.as_str()))
            .chain(
                error
                    .notes
                    .iter()
                    .take(if verbose { usize::MAX } else { 0 })
                    .map(|note| (note.span, "note", note.message.as_str())),
            )
        {
            let location = map.locate_display(span).and_then(|(file, span)| {
                let key = std::ptr::from_ref(file);
                let position = if let Some(slot) = indexes.iter().position(|(id, _)| *id == key) {
                    indexes[..=slot].rotate_right(1);
                    indexes[0].1.position(span.start)
                } else {
                    let index = LineIndex::new(&file.text);
                    let position = index.position(span.start);
                    let bytes = index.storage_bytes();
                    if bytes <= MAX_INDEX_BYTES {
                        while indexes.len() == MAX_INDEX_FILES
                            || bytes > MAX_INDEX_BYTES - index_bytes
                        {
                            let (_, oldest) = indexes.pop().expect("a full cache has entries");
                            index_bytes -= oldest.storage_bytes();
                        }
                        index_bytes += bytes;
                        indexes.insert(0, (key, index));
                    }
                    position
                };
                position.map(|position| (file, position))
            });
            let message = if verbose {
                message
            } else {
                source::compact_message(message)
            };
            if let Some((file, position)) = location {
                let path = std::path::Path::new(&file.path);
                let in_memory = build.is_some_and(|provider| {
                    provider.is_overlay(path)
                        || map
                            .generated_sources
                            .iter()
                            .any(|&i| std::ptr::eq(file, &map.sources[i]))
                });
                let path = relative_to
                    .as_ref()
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path);
                let path = path.to_string_lossy();
                let mut display = path.as_ref();
                if !verbose
                    && cfg!(windows)
                    && let Some(local) = path.strip_prefix(r"\\?\")
                    && local.as_bytes().get(1) == Some(&b':')
                {
                    display = local;
                }
                transcript::error_line(format_args!(
                    "{}{}:{}:{}: {label}: {message}",
                    if in_memory { "[in memory] " } else { "" },
                    display,
                    position.line + 1,
                    position.character + 1
                ));
            } else {
                transcript::error_line(format_args!("{label}: {message}"));
            }
        }
    }
}

fn write_expanded_token(
    out: &mut impl Write,
    engine: &TexEngine<'_>,
    token: latech_core::TexToken,
) -> io::Result<()> {
    match token.kind {
        TexTokenKind::Control(id) => write!(out, "Control({:?})", engine.name(id))?,
        kind => write!(out, "{kind:?}")?,
    }
    writeln!(
        out,
        " {}..{} expansion={:?} paragraph_end={} source={:?}",
        token.origin.span.start,
        token.origin.span.end,
        token.origin.expansion,
        engine.is_paragraph_end_primitive(token.kind),
        engine.source_map().source_slice(token.origin.span)
    )
}

fn publish_outputs(
    outputs: files::ValidatedOutputs,
    map: &SourceMap,
    primary: Option<files::PrimaryOutput<'_>>,
) -> Result<(), files::PublicationError> {
    for warning in outputs.publish(map, primary)? {
        transcript::error_line(format_args!("latech: warning: {warning}"));
    }
    Ok(())
}

fn run_source_format(
    source: &str,
    initialization_path: &std::path::Path,
    job_path: &std::path::Path,
    include_directories: &[PathBuf],
    managed_outputs: &[PathBuf],
    limits: ExecutionLimits,
    interaction: Option<TexInteractionMode>,
) -> Result<ExitCode, Box<dyn Error>> {
    if fs::metadata(job_path)?.len() > 16 * 1024 * 1024 {
        return Err("format job input exceeds 16 MiB".into());
    }
    let job_source = fs::read_to_string(job_path)?;
    let initialization_path = fs::canonicalize(initialization_path)?;
    let job_path = fs::canonicalize(job_path)?;
    let mut initialization_files = files::LocalFiles::new(
        initialization_path
            .parent()
            .ok_or("initialization input has no parent")?,
    );
    for directory in include_directories {
        initialization_files.add_root(directory.clone());
    }
    let mut engine = TexEngine::initialization_with_provider(
        source,
        &initialization_path.to_string_lossy(),
        &mut initialization_files,
    );
    apply_print_layout(&mut engine)?;
    limits.set_initial_codes(&mut engine)?;
    engine.enable_format_capture()?;
    limits.set_token_budget(&mut engine)?;
    loop {
        let error = match engine.next() {
            Ok(Some(token)) if engine.initialization_output_allowed(token.kind) => continue,
            Ok(Some(token)) => {
                let kind = match token.kind {
                    TexTokenKind::Control(id) => {
                        format!("control sequence \\{}", engine.name(id))
                    }
                    kind => format!("{kind:?}"),
                };
                engine.source_map().error(
                    token.origin,
                    format!("initialization source produced unsupported document output: {kind}"),
                )
            }
            Ok(None) => break,
            Err(error) => error,
        };
        report_initialization_progress(&engine);
        report_project_error(engine.source_map(), &error);
        return Ok(ExitCode::FAILURE);
    }
    // Snapshot first: taking the map drains provenance needed by the format.
    let format = match engine.capture_format() {
        Ok(format) => format,
        Err(error) => {
            report_initialization_progress(&engine);
            report_project_error(engine.source_map(), &error);
            return Ok(ExitCode::FAILURE);
        }
    };
    report_initialization_progress(&engine);
    let initialization_diagnostics = engine.diagnostic_count();
    let initialization_map = engine.take_source_map();
    drop(engine);
    drop(initialization_files);

    let mut job_files =
        files::LocalFiles::new(job_path.parent().ok_or("format job input has no parent")?);
    for directory in include_directories {
        job_files.add_root(directory.clone());
    }
    for path in managed_outputs {
        job_files.manage_output(
            &job_path
                .parent()
                .ok_or("format job input has no parent")?
                .join(path),
        )?;
    }
    // Keep initialization outputs available to the job without publishing them
    // before the entire command succeeds.
    for generated in &initialization_map.generated_files {
        job_files.manage_output(std::path::Path::new(&generated.path))?;
        job_files.overlay(
            std::path::Path::new(&generated.path),
            generated.text.as_str(),
        )?;
    }
    let mut engine = match format.start_job_with_provider(
        &job_source,
        &job_path.to_string_lossy(),
        &mut job_files,
    ) {
        Ok(engine) => engine,
        Err(error) => {
            report_project_error(format.source_map(), &error);
            return Ok(ExitCode::FAILURE);
        }
    };
    apply_print_layout(&mut engine)?;
    limits.set_token_budget(&mut engine)?;
    if let Some(mode) = interaction {
        engine.enable_error_recovery(mode)?;
    }
    let mut out = BufWriter::new(io::stdout().lock());
    loop {
        match engine.next() {
            Ok(Some(token)) => write_expanded_token(&mut out, &engine, token)?,
            Ok(None) => break,
            Err(error) => {
                out.flush()?;
                if interaction.is_some() {
                    report_project_diagnostics(&engine.take_source_map(), Some(&error));
                } else {
                    report_project_error(engine.source_map(), &error);
                }
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    out.flush()?;
    let execution_tokens = engine.execution_token_count();
    let job_diagnostics = engine.diagnostic_count();
    let shipped_pages = engine.shipped_pages().len();
    for (index, page) in engine.shipped_pages().iter().enumerate() {
        eprintln!(
            "Shipped source page {}: {}sp wide, {}sp high, {}sp deep, {} top-level nodes, {} special(s); semantic page retained during execution, PDF serialization unavailable",
            index + 1,
            page.width_sp,
            page.height_sp,
            page.depth_sp,
            page.node_count(),
            page.specials().len()
        );
    }
    let mut map = engine.take_source_map();
    drop(engine);
    // An included initialization output is still a generated snapshot, even
    // though this second execution read it through a fresh provider overlay.
    // Main inputs and the saved format's protected sources keep their roles.
    for (index, file) in map.sources.iter().enumerate() {
        if index > map.main_source
            && initialization_map.generated_files.iter().any(|generated| {
                let same_path = if cfg!(windows) {
                    file.path.eq_ignore_ascii_case(&generated.path)
                } else {
                    file.path == generated.path
                };
                same_path && file.text.as_ref() == generated.text
            })
            && !map.generated_sources.contains(&index)
        {
            map.generated_sources.push(index);
        }
    }
    // Keep document outputs first so retained initialization inputs remain
    // protected. Append the surviving fresh initialization outputs afterward.
    let first_initialization_output = map.generated_files.len();
    for generated in &initialization_map.generated_files {
        if !map.generated_files.iter().any(|file| {
            if cfg!(windows) {
                file.path.eq_ignore_ascii_case(&generated.path)
            } else {
                file.path == generated.path
            }
        }) {
            map.generated_files.push(generated.clone());
        }
    }
    let outputs = files::validate_outputs_with_initialization(
        &map,
        None,
        &initialization_map,
        first_initialization_output,
    )?;
    publish_outputs(outputs, &map, None)?;
    report_project_diagnostics(&initialization_map, None);
    report_project_diagnostics(&map, None);
    eprintln!(
        "Expanded source-format job ({} initialization raw tokens, {execution_tokens} job raw tokens, {} generated file(s), {shipped_pages} shipped semantic page(s)); in-memory format, no PDF serialization",
        format.initialization_token_count(),
        map.generated_files.len(),
    );
    Ok(if initialization_diagnostics + job_diagnostics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

const HELP: &str = "Latech: experimental Rust LaTeX toolchain\n\nUsage:\n  latech build [paper.tex | directory] [-o paper.pdf] [--texlive-root directory] [--verbose]\n  latech compile <file.tex> [-I directory] [--font font.ttf|font.otf] [--variation axis=value]... [--instance name] [-o output.pdf]\n  latech bibtex <job.aux> ... | latech biber <job.bcf> ...\n  latech math <expression.tex> [--font font.ttf|font.otf] [--variation axis=value]... [--instance name] [-o output.svg|mathml|png] [--display] [--size pixels-per-em]\n  latech glyph <character> [--font font.ttf|font.otf] [--variation axis=value]... [--instance name] [-o glyph.png|glyph.svg] [--size pixels-per-em]\n  latech font-metrics [--font font.ttf|font.otf] [--variation axis=value]... [--instance name]\n  latech expand <file.tex> [--latex] [-I directory] [--max-tokens count]\n  latech initex <file.tex> [--code-limits native|tex82|etex] [-I directory] [--max-tokens count]\n  latech run-format <init.tex> <job.tex> [--code-limits native|tex82|etex] [-I directory] [--managed-output path] [--max-tokens count]\n  latech run-format --format <format.ltf> <job.tex> [run-format options]\n  latech trace <file.tex> [-I directory]\n  latech check <file.tex> [--lint CODE=LEVEL]...\n  latech syntax <file.tex>\n  latech tokens <file.tex>\n  latech bench-lex <file.tex> <iterations>\n  latech demo-pdf <output.pdf>\n\nCompiler: source-executed native LaTeX bootstrap, classes/packages, article layout and math.\nCompatibility and limits: docs/KERNEL.md, docs/ARTICLE.md, docs/MATH.md.\n-I: additional local class/package/input directory; repeatable, no automatic downloads\nmath: bare TeX expression to native glyph-path SVG, MathML or software-rasterized PNG\ncompile --font: TrueType (including fvar/gvar/HVAR/MVAR instances), static CFF1 font, shared metrics and PDF embedding; default is bundled Libertinus\n--variation axis=value: select a variable-font design coordinate (repeatable); --instance selects a named fvar instance\nglyph: native unhinted TrueType/CFF1 outlines to PNG or SVG; --size specifies pixels per em\nfont-metrics: print horizontal, vertical and gasp font metrics for the selected static or variable instance\nexpand: executed catcode-aware tokens; --latex loads the native bootstrap\ninitex: execute initialization source and persist staged text outputs; disk format dumps and source-profile PDF serialization are unsupported\nrun-format: execute INITEX through dump, capture an in-memory format, then print executed job tokens and shipout summaries; no source-profile PDF serialization\n--managed-output: caller-declared replaceable job artifact, relative to job input directory; repeatable for run-format; main/format and binary inputs stay protected\n--max-tokens: explicit finite budget for initex/expand and each run-format phase; other resource guards still apply\ntrace: compiler layout/source mappings; syntax: recoverable editor tree and symbols\ncheck: raw source lint diagnostics; editor server: latech-lsp (stdio)\n";

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let Some(command) = args
        .next()
        .filter(|command| command != "--help" && command != "-h")
    else {
        print!(
            "{HELP}Repeat --lint CODE=LEVEL to configure {}. Levels are off, warning (default), and error.\n{INTERACTION_HELP}{TYPE1_HELP}{SOURCE_HELP}{}{}",
            LintPolicy::CODES.join(", "),
            native_format::HELP,
            bibtex::HELP
        );
        print!("{}", biber::HELP);
        return Ok(ExitCode::SUCCESS);
    };
    if command == "type1-glyph" {
        return type1_glyph::run(args);
    }
    if (command == "initex" || command == "run-format")
        && args
            .peek()
            .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        print!("{HELP}{}{INTERACTION_HELP}", native_format::HELP);
        return Ok(ExitCode::SUCCESS);
    }
    if command == "make-format" {
        return native_format::run(args);
    }
    if command == "migrate-format" {
        return native_format::rewrite(args, native_format::Rewrite::Migrate);
    }
    if command == "upgrade-format" {
        return native_format::rewrite(args, native_format::Rewrite::Upgrade);
    }
    if command == "run-format" && args.peek().is_some_and(|argument| argument == "--format") {
        args.next();
        return native_format::replay(args);
    }
    if command == "bibtex" {
        return bibtex::run(args);
    }
    if command == "biber" {
        return biber::run(args);
    }
    if command == "build" {
        return source::build(args);
    }
    if command == "source-pdf" {
        return source::run(source::Target::Pdf(Default::default()), args);
    }
    if command == "source-dvi" {
        return source::run(source::Target::Dvi, args);
    }
    if command == "--version" {
        println!("latech {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    if command == "glyph" {
        return font_glyph::run(args);
    }
    if command == "font-metrics" {
        return font_metrics::run(args);
    }
    if !matches!(
        command.to_str(),
        Some(
            "check"
                | "syntax"
                | "tokens"
                | "bench-lex"
                | "demo-pdf"
                | "compile"
                | "math"
                | "expand"
                | "initex"
                | "run-format"
                | "trace"
        )
    ) {
        return Err(format!("unknown command: {}\n{HELP}", command.to_string_lossy()).into());
    }
    let path = args.next().ok_or("missing file path; use --help")?;
    let format_job = if command == "run-format" {
        Some(PathBuf::from(
            args.next()
                .ok_or("run-format expects <init.tex> <job.tex>")?,
        ))
    } else {
        None
    };
    let mut managed_outputs = Vec::new();
    let iterations = if command == "bench-lex" {
        let value = args.next().ok_or("missing iteration count")?;
        let count: u32 = value
            .to_str()
            .ok_or("iteration count is not UTF-8")?
            .parse()?;
        if count == 0 {
            return Err("iteration count must be greater than zero".into());
        }
        Some(count)
    } else {
        None
    };
    let mut display_mode = false;
    let mut raster_size = None;
    let mut include_directories = Vec::new();
    let mut latex_expansion = false;
    let mut limits = ExecutionLimits::default();
    let mut interaction = None;
    let mut font_path = None;
    let mut font_instance = None;
    let mut font_variations = Vec::new();
    let mut lint_policy = LintPolicy::default();
    let output = if command == "check" {
        while let Some(option) = args.next() {
            if option != "--lint" {
                return Err("check expects --lint CODE=LEVEL".into());
            }
            let setting = args.next().ok_or("--lint expects CODE=LEVEL")?;
            let (code, level) = setting
                .to_str()
                .and_then(|value| value.split_once('='))
                .ok_or("--lint expects CODE=LEVEL")?;
            lint_policy
                .set(code, level)
                .map_err(|error| format!("--lint {code:?}: {error}"))?;
        }
        None
    } else if command == "math" {
        let mut output = None;
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("--display") if !display_mode => display_mode = true,
                Some("--font") if font_path.is_none() => {
                    font_path = Some(PathBuf::from(args.next().ok_or("--font expects a .ttf or .otf path")?));
                }
                Some("--variation") => font_variations.push(font_input::parse_variation(
                    &args.next().ok_or("--variation expects <axis>=<value>")?,
                )?),
                Some("--instance") if font_instance.is_none() => {
                    font_instance = Some(
                        args.next()
                            .ok_or("--instance expects a named variation instance")?
                            .to_str()
                            .ok_or("instance name is not UTF-8")?
                            .to_owned(),
                    );
                }
                Some("--size") if raster_size.is_none() => raster_size = Some(args.next().ok_or("missing raster size")?.to_str().ok_or("raster size is not UTF-8")?.parse::<f32>()?),
                Some("-o") if output.is_none() => {
                    output = Some(PathBuf::from(
                        args.next().ok_or("missing output path after -o")?,
                    ))
                }
                _ => return Err("math accepts -o <output.svg|mathml|png>, --font <font.ttf|font.otf>, --variation <axis>=<value>, --instance <name>, --display, and --size <pixels-per-em> for PNG".into()),
            }
        }
        Some(output.unwrap_or_else(|| PathBuf::from(&path).with_extension("svg")))
    } else if matches!(
        command.to_str(),
        Some("compile" | "expand" | "trace" | "initex" | "run-format")
    ) {
        let mut output = None;
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("-o") if command == "compile" && output.is_none() => {
                    output = Some(PathBuf::from(
                        args.next().ok_or("missing output path after -o")?,
                    ));
                }
                Some("--font") if command == "compile" && font_path.is_none() => {
                    font_path = Some(PathBuf::from(args.next().ok_or("--font expects a .ttf or .otf path")?));
                }
                Some("--variation") if command == "compile" => {
                    font_variations.push(font_input::parse_variation(
                        &args.next().ok_or("--variation expects <axis>=<value>")?,
                    )?);
                }
                Some("--instance") if command == "compile" && font_instance.is_none() => {
                    font_instance = Some(
                        args.next()
                            .ok_or("--instance expects a named variation instance")?
                            .to_str()
                            .ok_or("instance name is not UTF-8")?
                            .to_owned(),
                    );
                }
                Some("-I" | "--include-directory") => {
                    let directory =
                        fs::canonicalize(args.next().ok_or("missing input directory after -I")?)?;
                    if !directory.is_dir() {
                        return Err("-I requires a directory".into());
                    }
                    if include_directories.len() >= 64 {
                        return Err("at most 64 input directories may be supplied".into());
                    }
                    include_directories.push(directory);
                }
                Some("--managed-output") if command == "run-format" => {
                    if managed_outputs.len() >= 256 {
                        return Err("at most 256 managed output paths may be supplied".into());
                    }
                    managed_outputs.push(PathBuf::from(args.next().ok_or("missing path after --managed-output")?));
                }
                Some("--latex") if command == "expand" && !latex_expansion => {
                    latex_expansion = true
                }
                Some("--code-limits") if command == "initex" || command == "run-format" => {
                    limits.parse_codes(args.next())?;
                }
                Some("--max-tokens")
                    if matches!(command.to_str(), Some("initex" | "expand" | "run-format"))
                        && limits.tokens.is_none() =>
                {
                    limits.tokens = Some(args.next().ok_or("missing count after --max-tokens")?
                        .to_str().ok_or("token budget is not UTF-8")?.parse::<usize>()?);
                }
                Some(option)
                    if matches!(command.to_str(), Some("initex" | "expand" | "run-format"))
                        && (option == "--interaction" || option.starts_with("--interaction=")) =>
                {
                    parse_interaction_option(option, &mut args, &mut interaction)?;
                }
                _ => return Err(
                    "expected -I <directory>, -o <output.pdf>, --font <font.ttf|font.otf>, --variation <axis>=<value> or --instance <name> for compile, --latex for expand, --managed-output <path> for run-format, --code-limits native|tex82|etex for initex/run-format, or --max-tokens <count> or --interaction=<mode> for initex/expand/run-format"
                        .into(),
                ),
            }
        }
        if command == "compile" {
            Some(output.unwrap_or_else(|| PathBuf::from(&path).with_extension("pdf")))
        } else {
            None
        }
    } else {
        None
    };
    if args.next().is_some() {
        return Err("unexpected extra argument; use --help".into());
    }

    if command == "demo-pdf" {
        files::write_output(std::path::Path::new(&path), &latech_pdf::demo_pdf())?;
        println!("Wrote PDF backend demo to {}", path.to_string_lossy());
        return Ok(ExitCode::SUCCESS);
    }

    let started = Instant::now();
    if matches!(
        command.to_str(),
        Some("compile" | "expand" | "trace" | "initex" | "run-format" | "math")
    ) && fs::metadata(&path)?.len() > 16 * 1024 * 1024
    {
        return Err("compiler input exceeds 16 MiB".into());
    }
    let source = fs::read_to_string(&path)?;
    if let Some(job_path) = format_job {
        return run_source_format(
            &source,
            std::path::Path::new(&path),
            &job_path,
            &include_directories,
            &managed_outputs,
            limits,
            interaction,
        );
    }
    if command == "math" {
        let output = output.expect("math output path exists");
        if fs::canonicalize(&output).ok().as_ref() == Some(&fs::canonicalize(&path)?) {
            return Err("output path refers to the input file".into());
        }
        let supplied_font = font_path
            .as_deref()
            .map(font_input::FontInput::read)
            .transpose()?;
        let font = font_input::parse_font(
            supplied_font
                .as_ref()
                .map_or(BUNDLED_FONT, |input| input.data.as_slice()),
            font_instance.as_deref(),
            &font_variations,
        )?;
        let write_math_output = |bytes: &[u8]| -> Result<(), Box<dyn Error>> {
            if let Some(input) = &supplied_font {
                let mut map = SourceMap::default();
                input.record(&mut map);
                files::validate_outputs(&map, Some(&output))?;
            }
            files::write_output(&output, bytes)?;
            Ok(())
        };
        if output
            .extension()
            .is_some_and(|extension| extension == "png")
        {
            let options = RasterMathOptions {
                display_mode,
                pixels_per_em: raster_size.unwrap_or(64.0),
                ..RasterMathOptions::default()
            };
            let rendered = match render_math_raster_with_font(&source, options, &font) {
                Ok(rendered) => rendered,
                Err(error) => {
                    eprintln!(
                        "math raster: {} ({}..{})",
                        error.message, error.span.start, error.span.end
                    );
                    return Ok(ExitCode::FAILURE);
                }
            };
            let png = encode_png_rgba(rendered.width, rendered.height, &rendered.rgba)?;
            write_math_output(&png)?;
            println!(
                "Rasterized math to {} ({}x{} pixels; baseline {:.3}px; {:.3} ms total)",
                output.display(),
                rendered.width,
                rendered.height,
                rendered.baseline,
                started.elapsed().as_secs_f64() * 1000.0
            );
            return Ok(ExitCode::SUCCESS);
        }
        if raster_size.is_some() {
            return Err("--size applies to PNG math output".into());
        }
        let format = if output.extension().is_some_and(|ext| ext == "mathml") {
            MathFormat::Mathml
        } else {
            MathFormat::Svg
        };
        let rendered = match render_math_format_with_font(
            &source,
            MathOptions { display_mode },
            &font,
            format,
        ) {
            Ok(rendered) => rendered,
            Err(error) => {
                let map = SourceMap {
                    sources: vec![latech_core::SourceFile {
                        path: path.to_string_lossy().into_owned(),
                        text: source.as_str().into(),
                        span: latech_core::Span {
                            start: 0,
                            end: source.len(),
                        },
                        included_from: None,
                    }],
                    ..SourceMap::default()
                };
                report_project_error(&map, &error);
                return Ok(ExitCode::FAILURE);
            }
        };
        let body = if format == MathFormat::Mathml {
            &rendered.mathml
        } else {
            &rendered.svg
        };
        write_math_output(body.as_bytes())?;
        println!(
            "Rendered math to {} ({:.3} em wide, {:.3} em high, {:.3} em deep; {:.3} ms total)",
            output.display(),
            rendered.width,
            rendered.height,
            rendered.depth,
            started.elapsed().as_secs_f64() * 1000.0
        );
        return Ok(ExitCode::SUCCESS);
    }
    if command == "syntax" {
        let tree = parse(&source);
        let mut out = BufWriter::new(io::stdout().lock());
        for (id, node) in tree.nodes.iter().enumerate() {
            write!(out, "node {id}: ")?;
            match tree.environment(node) {
                Some(name) => write!(out, "Environment {{ name: {name:?} }}")?,
                None => write!(out, "{:?}", node.kind())?,
            }
            let (span, parent) = (node.span(), node.parent());
            write!(
                out,
                " {}..{} parent={parent:?} children=[",
                span.start, span.end
            )?;
            let mut children = tree.children(id);
            if let Some(first) = children.next() {
                write!(out, "{first}")?;
                for child in children {
                    write!(out, ", {child}")?;
                }
            }
            writeln!(out, "]")?;
        }
        for (id, symbol) in tree.symbols.iter().enumerate() {
            writeln!(
                out,
                "symbol {id}: {:?} {:?} {}..{} scope={} target={:?}",
                symbol.kind,
                symbol.name,
                symbol.span.start,
                symbol.span.end,
                symbol.scope,
                symbol.target
            )?;
        }
        for diagnostic in &tree.diagnostics {
            writeln!(
                out,
                "{} {}..{}: {}",
                diagnostic.code, diagnostic.span.start, diagnostic.span.end, diagnostic.message
            )?;
        }
        out.flush()?;
        return Ok(
            if tree
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            },
        );
    }
    if command == "expand" || command == "initex" {
        let absolute = fs::canonicalize(&path)?;
        let mut files = files::LocalFiles::new(absolute.parent().ok_or("input has no parent")?);
        for directory in &include_directories {
            files.add_root(directory.clone());
        }
        let initialization = command == "initex";
        let mut engine = if initialization {
            TexEngine::initialization_with_provider(
                &source,
                &absolute.to_string_lossy(),
                &mut files,
            )
        } else {
            TexEngine::with_provider(&source, &absolute.to_string_lossy(), &mut files)
        };
        apply_print_layout(&mut engine)?;
        limits.set_initial_codes(&mut engine)?;
        limits.set_token_budget(&mut engine)?;
        if let Some(mode) = interaction {
            engine.enable_error_recovery(mode)?;
        }
        if latex_expansion {
            engine.enable_latex()?;
        }
        let mut out = BufWriter::new(io::stdout().lock());
        loop {
            match engine.next() {
                Ok(Some(token)) => {
                    if initialization {
                        if engine.initialization_output_allowed(token.kind) {
                            continue;
                        }
                        let kind = match token.kind {
                            TexTokenKind::Control(id) => {
                                format!("control sequence \\{}", engine.name(id))
                            }
                            kind => format!("{kind:?}"),
                        };
                        let error = engine.source_map().error(
                            token.origin,
                            format!(
                                "initialization source produced unsupported document output: {kind}"
                            ),
                        );
                        report_initialization_progress(&engine);
                        let map = engine.take_source_map();
                        report_project_diagnostics(&map, Some(&error));
                        return Ok(ExitCode::FAILURE);
                    }
                    write_expanded_token(&mut out, &engine, token)?;
                }
                Ok(None) => break,
                Err(error) => {
                    out.flush()?;
                    if initialization {
                        report_initialization_progress(&engine);
                    }
                    let map = engine.take_source_map();
                    report_project_diagnostics(&map, Some(&error));
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
        out.flush()?;
        let execution_tokens = engine.execution_token_count();
        let diagnostic_count = engine.diagnostic_count();
        if initialization && !engine.shipped_pages().is_empty() {
            let error = engine.source_map().error(engine.shipped_pages()[0].origin,
                "initialization shipped page material, but source-profile PDF serialization is not implemented; use the Rust semantic-page API for execution inspection");
            report_initialization_progress(&engine);
            report_project_error(engine.source_map(), &error);
            return Ok(ExitCode::FAILURE);
        }
        let map = engine.take_source_map();
        report_project_diagnostics(&map, None);
        let outputs = files::validate_outputs(&map, None)?;
        publish_outputs(outputs, &map, None)?;
        if initialization {
            println!(
                "Executed initialization source ({} raw tokens, {} provenance entries, {} generated file(s))",
                execution_tokens,
                map.expansions.len(),
                map.generated_files.len()
            );
        }
        return Ok(if diagnostic_count == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    if command == "trace" {
        let font = Font::parse(BUNDLED_FONT)?;
        let absolute = fs::canonicalize(&path)?;
        let mut files =
            files::LocalFiles::new(absolute.parent().ok_or("input has no parent directory")?);
        for directory in &include_directories {
            files.add_root(directory.clone());
        }
        let document =
            match compile_with_provider(&source, &absolute.to_string_lossy(), &font, &mut files) {
                Ok(document) => document,
                Err(error) => {
                    report_project_diagnostics(&error.source_map, Some(&error.error));
                    return Ok(ExitCode::FAILURE);
                }
            };
        for (index, file) in document.source_map.sources.iter().enumerate() {
            println!(
                "source {}..{}: {:?} included-from={:?} role={}",
                file.span.start,
                file.span.end,
                file.path,
                file.included_from,
                if document.source_map.stream_sources.contains(&index) {
                    "stream"
                } else if document.source_map.generated_sources.contains(&index) {
                    "generated"
                } else {
                    "executed"
                }
            );
        }
        for file in &document.source_map.binary_sources {
            println!(
                "binary-source {:?}: {} bytes loaded-from={:?}",
                file.path, file.byte_len, file.loaded_from
            );
        }
        for file in &document.source_map.generated_files {
            println!(
                "generated-file {:?}: {} bytes origin={:?}",
                file.path,
                file.text.len(),
                file.origin
            );
        }
        report_project_diagnostics(&document.source_map, None);
        for (id, trace) in document.source_map.expansions.iter().enumerate() {
            println!(
                "expansion {id}: {:?} call={}..{} parent={:?} definition={}..{} definition-parent={:?}",
                document.source_map.names[trace.name as usize],
                trace.call.span.start,
                trace.call.span.end,
                trace.call.expansion,
                trace.definition.span.start,
                trace.definition.span.end,
                trace.definition.expansion
            );
        }
        for (page, layout) in document.pages.iter().enumerate() {
            for (line, text) in layout.lines.iter().enumerate() {
                println!("page {} line {}: {:?}", page + 1, line + 1, text.text);
                for run in &text.sources {
                    println!(
                        "  text {}..{} <- source {}..{} expansion={:?} linear={} {:?}",
                        run.output.start,
                        run.output.end,
                        run.origin.span.start,
                        run.origin.span.end,
                        run.origin.expansion,
                        run.linear,
                        document.source_map.source_slice(run.origin.span)
                    );
                }
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(output) = output {
        if fs::canonicalize(&output).ok().as_ref() == Some(&fs::canonicalize(&path)?) {
            return Err("output path refers to the input file".into());
        }
        let supplied_font = font_path
            .as_deref()
            .map(font_input::FontInput::read)
            .transpose()?;
        let font = font_input::parse_font(
            supplied_font
                .as_ref()
                .map_or(BUNDLED_FONT, |input| input.data.as_slice()),
            font_instance.as_deref(),
            &font_variations,
        )?;
        let layout_started = Instant::now();
        let absolute = fs::canonicalize(&path)?;
        let mut files = files::LocalFiles::new(absolute.parent().ok_or("input has no parent")?);
        for directory in &include_directories {
            files.add_root(directory.clone());
        }
        let mut document =
            match compile_with_provider(&source, &absolute.to_string_lossy(), &font, &mut files) {
                Ok(document) => document,
                Err(error) => {
                    report_project_diagnostics(&error.source_map, Some(&error.error));
                    return Ok(ExitCode::FAILURE);
                }
            };
        if let Some(input) = &supplied_font {
            input.record(&mut document.source_map);
        }
        let layout_elapsed = layout_started.elapsed();
        report_project_diagnostics(&document.source_map, None);
        let outputs = files::validate_outputs(&document.source_map, Some(&output))?;
        let pdf_started = Instant::now();
        let pdf = latech_pdf::render(&document, &font)?;
        let pdf_elapsed = pdf_started.elapsed();
        publish_outputs(
            outputs,
            &document.source_map,
            Some(files::PrimaryOutput::First(&pdf)),
        )?;
        println!(
            "Compiled {} page(s) to {} ({} bytes; parse/layout {:.3} ms, PDF {:.3} ms, total {:.3} ms)",
            document.pages.len(),
            output.display(),
            pdf.len(),
            layout_elapsed.as_secs_f64() * 1000.0,
            pdf_elapsed.as_secs_f64() * 1000.0,
            started.elapsed().as_secs_f64() * 1000.0
        );
        return Ok(ExitCode::SUCCESS);
    }
    if command == "tokens" {
        let mut out = BufWriter::new(io::stdout().lock());
        for token in Lexer::new(&source) {
            writeln!(
                out,
                "{:?} {}..{} {:?}",
                token.kind,
                token.span.start,
                token.span.end,
                &source[token.span.start..token.span.end]
            )?;
        }
        out.flush()?;
    } else if let Some(iterations) = iterations {
        // Microbenchmark only: excludes startup, disk I/O, parsing, linting, and PDF output.
        black_box(Lexer::new(black_box(&source)).count());
        let started = Instant::now();
        let mut tokens = 0_u64;
        for _ in 0..iterations {
            tokens += black_box(Lexer::new(black_box(&source)).count()) as u64;
        }
        let elapsed = started.elapsed();
        let mib = source.len() as f64 * f64::from(iterations) / (1024.0 * 1024.0);
        println!(
            "lexer only: {tokens} tokens, {iterations} iterations, {:.3} ms, {:.2} MiB/s",
            elapsed.as_secs_f64() * 1000.0,
            mib / elapsed.as_secs_f64()
        );
    } else {
        let mut diagnostics = if lint_policy.enabled(LintPolicy::UNDEFINED_LABEL)
            && let Ok(absolute) = fs::canonicalize(&path)
            && let Some(root) = absolute.parent()
            && let Some(name) = absolute.to_str()
        {
            lint_with_provider(name, &source, &mut files::LocalFiles::for_lint(root))
        } else {
            lint(&source)
        };
        lint_policy.apply(&mut diagnostics);
        if !diagnostics.is_empty() {
            let index = LineIndex::new(&source);
            let mut out = BufWriter::new(io::stdout().lock());
            let path = path.to_string_lossy();
            for diagnostic in &diagnostics {
                let position = index
                    .position(diagnostic.span.start)
                    .ok_or("invalid diagnostic span")?;
                writeln!(
                    out,
                    "{path}:{}:{}: {:?} {}: {}",
                    position.line + 1,
                    position.character + 1,
                    diagnostic.severity,
                    diagnostic.code,
                    diagnostic.message
                )?;
            }
            out.flush()?;
        }
        if diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
        {
            return Ok(ExitCode::FAILURE);
        }
        println!("Structural check finished; this does not establish TeX validity.");
    }
    Ok(ExitCode::SUCCESS)
}

/// Run the native CLI and return its process exit code.
pub fn main_entry() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("latech: {error}");
            ExitCode::FAILURE
        }
    }
}
