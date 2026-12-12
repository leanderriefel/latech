//! One configured source root. Only plain paths and options cross
//! worker queues; decoded Rc formats and search indexes stay on the worker.
use super::*;
use latech_core::{BinarySource, InputProvider, TexEngine, TexFormat, TraceNote};
use latech_host::{LocalFiles, TexLiveTree};
use latech_pdf::{
    SourceBackend, SourceExecution, SourcePaint, SourcePaintError, SourcePaintOptions,
    SourcePdfOptions, SourceRenderData, paint_source,
};
use std::{collections::BTreeMap, io::Read, rc::Rc};

const MAX_PROFILE_BYTES: usize = 64 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const MAX_JOB_TOKENS: usize = 16_000_000;
const MAX_NOTICES: usize = 64;
const MAX_RELATED: usize = 8;
const MAX_MESSAGE_BYTES: usize = 4096;

#[derive(Clone)]
pub(super) struct Profile {
    pub(super) revision: u64,
    pub(super) paint: SourcePaintOptions,
    root_uri: String,
    root: PathBuf,
    format: PathBuf,
    roots: Vec<PathBuf>,
    trees: Vec<PathBuf>,
    managed: Vec<PathBuf>,
    tokens: usize,
    watch_paths: Arc<Mutex<Vec<PathBuf>>>,
}

#[derive(Default)]
pub(super) struct Settings {
    revision: u64,
    profile: Option<Arc<Profile>>,
}

impl Settings {
    pub(super) fn profile(&self, uri: &str) -> Option<Arc<Profile>> {
        self.profile
            .as_ref()
            .filter(|profile| profile.root_uri == uri)
            .cloned()
    }

    pub(super) fn current(&self) -> Option<Arc<Profile>> {
        self.profile.clone()
    }

    pub(super) fn is_current(&self, profile: &Arc<Profile>) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, profile))
    }

    pub(super) fn configure(&mut self, params: &Value) -> Result<bool, String> {
        let Some(value) = params
            .get("settings")
            .and_then(|value| value.get("latech"))
            .and_then(|value| value.get("sourceDiagnostics"))
        else {
            return Ok(false);
        };
        if value.is_null() && self.profile.is_none() {
            return Ok(false);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("source profile revision exhausted")?;
        let profile = if value.is_null() {
            None
        } else {
            Some(Arc::new(Profile::decode(value, revision)?))
        };
        self.profile = profile;
        self.revision = revision;
        Ok(true)
    }

    pub(super) fn reload(&mut self, expected: &Arc<Profile>) -> Result<bool, String> {
        if !self.is_current(expected) {
            return Ok(false);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("source profile revision exhausted")?;
        let mut profile = (**expected).clone();
        profile.revision = revision;
        profile.watch_paths = Arc::default();
        self.profile = Some(Arc::new(profile));
        self.revision = revision;
        Ok(true)
    }
}

impl Profile {
    fn decode(value: &Value, revision: u64) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or("sourceDiagnostics must be an object or null")?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "rootUri"
                    | "format"
                    | "includeDirectories"
                    | "texmfTrees"
                    | "managedOutputs"
                    | "maxTokens"
                    | "fontMap"
                    | "encodings"
                    | "unicodeMap"
                    | "backend"
                    | "psHeaders"
                    | "eps"
                    | "paper"
            ) {
                return Err(format!("unknown sourceDiagnostics option: {key}"));
            }
        }
        let mut bytes = 0;
        let root_uri = text(
            value
                .get("rootUri")
                .ok_or("sourceDiagnostics requires rootUri")?,
            &mut bytes,
        )?;
        let root = file_uri_path(root_uri)?;
        let format = output_path(text(
            value
                .get("format")
                .ok_or("sourceDiagnostics requires format")?,
            &mut bytes,
        )?)?;
        let roots = paths(value.get("includeDirectories"), 64, true, &mut bytes)?;
        let trees = paths(value.get("texmfTrees"), 16, true, &mut bytes)?;
        let managed = paths(value.get("managedOutputs"), 256, false, &mut bytes)?;
        let paint = SourcePaintOptions {
            font_map: resource_map(value, "fontMap", &mut bytes)?,
            encodings: resource_map(value, "encodings", &mut bytes)?,
            unicode_map: resource_map(value, "unicodeMap", &mut bytes)?,
            paper: paper_options(value)?,
            backend: match value.get("backend").map_or(Some("native"), Value::as_str) {
                Some("native") => {
                    if let Some(name) = ["psHeaders", "eps"]
                        .into_iter()
                        .find(|name| value.get(name).is_some())
                    {
                        return Err(format!(
                            "sourceDiagnostics {name} requires the dvips backend"
                        ));
                    }
                    SourceBackend::Native
                }
                Some("dvips") => SourceBackend::Dvips {
                    headers: resource_map(value, "psHeaders", &mut bytes)?,
                    eps: resource_map(value, "eps", &mut bytes)?,
                },
                _ => return Err("sourceDiagnostics backend must be native or dvips".into()),
            },
            ..SourcePaintOptions::default()
        };
        let tokens = match value.get("maxTokens") {
            None => latech_core::MAX_TOKEN_BUDGET,
            Some(value) => value
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| (1..=MAX_JOB_TOKENS).contains(value))
                .ok_or("sourceDiagnostics maxTokens must be an integer in 1..16000000")?,
        };
        Ok(Self {
            revision,
            paint,
            root_uri: root_uri.to_owned(),
            root,
            format,
            roots,
            trees,
            managed,
            tokens,
            watch_paths: Arc::new(Mutex::new(Vec::new())),
        })
    }

    pub(super) fn context_changed(&self, params: &Value) -> bool {
        let known = self
            .watch_paths
            .lock()
            .expect("source watch identity lock")
            .clone();
        params
            .get("changes")
            .and_then(Value::as_array)
            .is_some_and(|changes| {
                changes.iter().any(|change| {
                    let Some(path) = change
                        .get("uri")
                        .and_then(Value::as_str)
                        .and_then(|uri| file_uri_path(uri).ok())
                    else {
                        return false;
                    };
                    same_path(&path, &self.format)
                        || known.iter().any(|old| same_path(old, &path))
                        || self
                            .trees
                            .iter()
                            .any(|tree| same_path(&path, &tree.join("ls-R")))
                })
            })
    }
}

fn text<'a>(value: &'a Value, bytes: &mut usize) -> Result<&'a str, String> {
    let value = value
        .as_str()
        .ok_or("source profile paths must be strings")?;
    account_text(value, bytes)?;
    Ok(value)
}

fn account_text(value: &str, bytes: &mut usize) -> Result<(), String> {
    if value.is_empty() || value.len() > MAX_PATH_BYTES || value.contains('\0') {
        return Err("source profile paths must contain 1..4096 non-NUL UTF-8 bytes".into());
    }
    *bytes = bytes
        .checked_add(value.len())
        .ok_or("source profile byte accounting overflow")?;
    if *bytes > MAX_PROFILE_BYTES {
        return Err("source profile options exceed 64 KiB".into());
    }
    Ok(())
}

pub(super) fn paths(
    value: Option<&Value>,
    limit: usize,
    absolute: bool,
    bytes: &mut usize,
) -> Result<Vec<PathBuf>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let values = value
        .as_array()
        .filter(|values| values.len() <= limit)
        .ok_or("invalid or excessive source profile path list")?;
    let mut paths = Vec::new();
    for value in values {
        let value = text(value, bytes)?;
        paths.push(
            if absolute
                || value
                    .get(..5)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
            {
                output_path(value)?
            } else {
                PathBuf::from(value)
            },
        );
    }
    Ok(paths)
}

fn resource_map(
    value: &Value,
    name: &str,
    bytes: &mut usize,
) -> Result<BTreeMap<String, String>, String> {
    let Some(value) = value.get(name) else {
        return Ok(BTreeMap::new());
    };
    let map = value
        .as_object()
        .filter(|map| map.len() <= 256)
        .ok_or_else(|| {
            format!("sourceDiagnostics {name} must be an object with at most 256 bindings")
        })?;
    map.iter()
        .map(|(key, value)| {
            account_text(key, bytes)?;
            let path = text(value, bytes)?;
            let path = if path
                .get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
            {
                file_uri_path(path)?.to_string_lossy().into_owned()
            } else {
                path.to_owned()
            };
            Ok((key.clone(), path))
        })
        .collect()
}

fn paper_options(value: &Value) -> Result<SourcePdfOptions, String> {
    let mut paper = SourcePdfOptions::default();
    let Some(value) = value.get("paper") else {
        return Ok(paper);
    };
    for (name, value) in value
        .as_object()
        .ok_or("sourceDiagnostics paper must be an object")?
        .iter()
    {
        let dimension = || {
            value.as_i64().ok_or_else(|| {
                format!("sourceDiagnostics paper.{name} must be an integer in scaled points")
            })
        };
        match name.as_str() {
            "widthSp" => paper.page_width_sp = Some(dimension()?),
            "heightSp" => paper.page_height_sp = Some(dimension()?),
            "offsetXSp" => paper.offset_x_sp = dimension()?,
            "offsetYSp" => paper.offset_y_sp = dimension()?,
            _ => return Err(format!("unknown sourceDiagnostics paper option: {name}")),
        }
    }
    Ok(paper)
}

pub(super) struct Context {
    format: TexFormat,
    format_path: PathBuf,
    format_bytes: usize,
    identity: String,
    roots: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
    indexes: Vec<PathBuf>,
}

impl Context {
    fn load(profile: &Profile) -> Result<Self, String> {
        let path = fs::canonicalize(&profile.format).map_err(|error| error.to_string())?;
        // Keep resolved watch identities even for a cached decode/index error.
        // A notification naming an alias target can then repair that context.
        let mut watched = vec![path.clone()];
        watched.extend(
            profile
                .trees
                .iter()
                .filter_map(|tree| fs::canonicalize(tree.join("ls-R")).ok()),
        );
        {
            let mut paths = profile
                .watch_paths
                .lock()
                .expect("source watch identity lock");
            for path in watched {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        let file = fs::File::open(&path).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() > latech_core::MAX_NATIVE_FORMAT_BYTES as u64 {
            return Err(
                "native diagnostic format must be a regular file no larger than 256 MiB".into(),
            );
        }
        let mut bytes = Vec::new();
        file.take(latech_core::MAX_NATIVE_FORMAT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > latech_core::MAX_NATIVE_FORMAT_BYTES {
            return Err("native diagnostic format exceeds 256 MiB".into());
        }
        let format = TexFormat::from_bytes(&bytes)?;
        let identity = format
            .stored_identity()
            .ok_or("native format identity is unavailable")?;
        let mut roots = Vec::new();
        for root in &profile.roots {
            let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
            if !root.is_dir() {
                return Err("includeDirectories requires directories".into());
            }
            roots.push(root);
        }
        let mut indexes = Vec::new();
        let mut trees = Vec::new();
        for tree in &profile.trees {
            let tree = Rc::new(TexLiveTree::from_directory(tree)?);
            indexes.push(tree.root().join("ls-R"));
            trees.push(tree);
        }
        Ok(Self {
            format,
            format_path: path,
            format_bytes: bytes.len(),
            identity,
            roots,
            trees,
            indexes,
        })
    }

    fn protects(&self, path: &Path) -> bool {
        std::iter::once(&self.format_path)
            .chain(&self.indexes)
            .any(|protected| same_path(protected, path))
    }

    pub(super) fn record_format(&self, map: &mut SourceMap) {
        map.binary_sources.push(BinarySource {
            path: self.format_path.to_string_lossy().into_owned(),
            byte_len: self.format_bytes,
            loaded_from: map.main_origin(),
        });
    }
}

/// Exactly one worker-local decoded context, including a cached load failure.
#[derive(Default)]
pub(super) struct Cache {
    entry: Option<(u64, Result<Context, String>)>,
}

// Index only physical calls in the open root. A generated control sequence
// retains the exact origin of its \csname token, not a literal name range.
pub(super) struct Definitions {
    generation: u64,
    targets: HashMap<Span, CallTarget>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallTarget {
    Local { name: u32, span: Span },
    Unavailable,
    Ambiguous,
}

impl Definitions {
    fn collect(
        map: &SourceMap,
        first: usize,
        generation: u64,
        stale: &dyn Fn() -> bool,
    ) -> Option<Self> {
        const MAX_CALLS: usize = 32_768;
        let main = map.main_source()?;
        let local = |span| {
            let (file, local) = map.locate(span)?;
            map.is_main_source(file).then_some(local)
        };
        let mut targets = HashMap::new();
        for (i, trace) in map.expansions.iter().skip(first).enumerate() {
            if i.is_multiple_of(1024) && stale() {
                return None;
            }
            if !(main.span.start..main.span.end).contains(&trace.call.span.start) {
                continue;
            }
            let Some(call) = local(trace.call.span) else {
                continue;
            };
            let name = map.names.get(trace.name as usize)?;
            let matches_name = |span: Span| {
                main.text.get(span.start..span.end).is_some_and(|text| {
                    text == "\\csname" || text.strip_prefix('\\') == Some(name.as_str())
                })
            };
            if !matches_name(call) {
                continue;
            }
            let target = match local(trace.definition.span) {
                Some(span) if matches_name(span) => CallTarget::Local {
                    name: trace.name,
                    span,
                },
                _ => CallTarget::Unavailable,
            };
            // A repeated template can select different names even when a
            // single \csname in another template defined all of them.
            let previous = targets.entry(call).or_insert(target);
            if *previous != target {
                *previous = CallTarget::Ambiguous;
            }
            if targets.len() > MAX_CALLS {
                return None;
            }
        }
        Some(Self {
            generation,
            targets,
        })
    }
}

pub(super) fn definition(
    versions: &VersionMap,
    root: &Document,
    uri: &str,
    pos: Position,
) -> Option<Value> {
    let definitions = {
        let state = versions.lock().expect("version state lock");
        let definitions = state.source_definitions.as_ref()?;
        if state.latest.get(uri) != Some(&definitions.generation) {
            return None;
        }
        Arc::clone(definitions)
    };
    let symbol = &root.syntax.symbols[root.symbol_at(root.offset(pos)?)?];
    if symbol.kind != SymbolKind::MacroReference {
        return None;
    }
    let target = match *definitions.targets.get(&symbol.span)? {
        CallTarget::Local { span, .. } => span,
        CallTarget::Unavailable => return None,
        CallTarget::Ambiguous => return Some(Value::Null),
    };
    if let Some(index) = symbol.target {
        let raw = root.syntax.symbols[index].span;
        // A macro trace records the copied meaning, not the \let declaration.
        if binding_command(&root.text, &root.syntax, raw) == Some("\\let") {
            return None;
        }
        // Keep the literal name selection when it belongs to this \csname.
        if constructed_control(&root.text, raw) {
            let tokens = &root.syntax.tokens;
            let before = tokens.partition_point(|token| token.span.start < raw.start);
            if tokens[..before]
                .iter()
                .rev()
                .find(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
                .is_some_and(|token| token.span == target)
            {
                return None;
            }
        }
    }
    let range = root.range(target)?;
    Some(json!({"uri":uri,"range":range}))
}

pub(super) struct Report {
    pub(super) definitions: Option<Definitions>,
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) revision: u64,
    pub(super) identity: Option<String>,
    pub(super) input_mode: Option<&'static str>,
    pub(super) succeeded: bool,
    pub(super) pages: usize,
    pub(super) omitted: usize,
    pub(super) log_message_count: usize,
}

impl Cache {
    pub(super) fn clear(&mut self) {
        self.entry = None;
    }

    pub(super) fn retain(&mut self, revision: Option<u64>) {
        if self
            .entry
            .as_ref()
            .is_some_and(|(cached, _)| Some(*cached) != revision)
        {
            self.clear();
        }
    }

    pub(super) fn context(&mut self, profile: &Profile) -> Result<&Context, &str> {
        if self
            .entry
            .as_ref()
            .is_none_or(|(revision, _)| *revision != profile.revision)
        {
            self.entry = Some((profile.revision, Context::load(profile)));
        }
        self.entry
            .as_ref()
            .expect("loaded source context")
            .1
            .as_ref()
            .map_err(String::as_str)
    }

    pub(super) fn diagnose(
        &mut self,
        job: &CompileJob,
        profile: &Profile,
        stale: &dyn Fn() -> bool,
    ) -> Option<Report> {
        let context = match self.context(profile) {
            Ok(context) => context,
            Err(error) => return Some(Report::configuration(profile, error)),
        };
        Some(match run(job, profile, context, stale) {
            Ok((map, error, pages, reports)) => {
                let mut locations = ExecutionLocations::new(&job.uri, &map);
                let mut diagnostics = Vec::new();
                for warning in map.warnings.iter().take(MAX_NOTICES) {
                    if stale() {
                        return None;
                    }
                    diagnostics.push(diagnostic(&mut locations, warning, true, true).1);
                }
                if stale() {
                    return None;
                }
                let omitted = map.warnings.len().saturating_sub(MAX_NOTICES);
                if omitted != 0 {
                    diagnostics.push(notice(format!(
                        "{omitted} further source compiler notices omitted by the diagnostic quota"
                    )));
                }
                if let Some(error) = &error {
                    diagnostics.push(diagnostic(&mut locations, error, false, true).1);
                }
                let succeeded = error.is_none() && reports == 0;
                let definitions = if succeeded {
                    Definitions::collect(
                        &map,
                        context.format.source_map().expansions.len(),
                        job.generation,
                        stale,
                    )
                } else {
                    None
                };
                Report {
                    definitions,
                    diagnostics,
                    revision: profile.revision,
                    identity: Some(context.identity.clone()),
                    input_mode: Some(match context.format.input_mode() {
                        latech_core::TexInputMode::Unicode => "unicode",
                        latech_core::TexInputMode::ClassicBytes => "classic-bytes",
                    }),
                    succeeded,
                    pages,
                    omitted,
                    log_message_count: map.log_messages.len(),
                }
            }
            Err(error) => Report::configuration(profile, &error),
        })
    }
}

impl Report {
    pub(super) fn configuration(profile: &Profile, error: &str) -> Self {
        Self {
            definitions: None,
            diagnostics: vec![configuration(error)],
            revision: profile.revision,
            identity: None,
            input_mode: None,
            succeeded: false,
            pages: 0,
            omitted: 0,
            log_message_count: 0,
        }
    }
}

type ExecutedDiagnostics = (SourceMap, Option<CompileError>, usize, usize);

fn run(
    job: &CompileJob,
    profile: &Profile,
    context: &Context,
    stale: &dyn Fn() -> bool,
) -> Result<ExecutedDiagnostics, String> {
    let mut files = context.files(profile, &job.overlays)?;
    let mut engine = context.start_job(profile, &job.text, &mut files)?;
    engine.set_cancellation_check(stale);
    match latech_pdf::execute_source(&mut engine) {
        Ok(execution) => Ok((
            execution.map,
            None,
            execution.pages.pages().len(),
            execution.diagnostics,
        )),
        Err(failure) => Ok((
            *failure.source_map,
            Some(failure.error),
            0,
            engine.diagnostic_count(),
        )),
    }
}

impl Context {
    pub(super) fn files(
        &self,
        profile: &Profile,
        buffers: &[(PathBuf, Arc<str>)],
    ) -> Result<SourceFiles<'_>, String> {
        let parent = profile
            .root
            .parent()
            .ok_or("source diagnostic root has no parent")?;
        let mut files = LocalFiles::new(parent);
        for root in &self.roots {
            files.add_root(root.clone());
        }
        for tree in &self.trees {
            files.add_texmf_tree(Rc::clone(tree));
        }
        let mut overlays = HashMap::<String, Arc<str>>::new();
        for (path, text) in buffers {
            let identity = fs::canonicalize(path).or_else(|_| {
                let parent = path
                    .parent()
                    .ok_or_else(|| std::io::Error::other("overlay has no parent"))?;
                let name = path
                    .file_name()
                    .ok_or_else(|| std::io::Error::other("overlay has no filename"))?;
                Ok::<_, std::io::Error>(fs::canonicalize(parent)?.join(name))
            });
            // Editors can hold an unrelated, not-yet-created directory tree. Such
            // a buffer cannot be reached by this local provider; leave ordinary
            // input resolution to report absence if the job actually requests it.
            let Ok(identity) = identity else {
                continue;
            };
            let key = identity.to_string_lossy().into_owned();
            #[cfg(windows)]
            let key = key.to_ascii_lowercase();
            if let Some(existing) = overlays.get(&key) {
                if existing.as_ref() != text.as_ref() {
                    return Err("conflicting open buffers refer to the same physical input".into());
                }
                continue;
            }
            files.overlay(&identity, Rc::<str>::from(text.as_ref()))?;
            overlays.insert(key, Arc::clone(text));
        }
        for path in &profile.managed {
            files.manage_output(&parent.join(path))?;
        }
        Ok(SourceFiles {
            inner: files,
            context: self,
        })
    }

    pub(super) fn start_job<'job>(
        &self,
        profile: &Profile,
        text: &'job str,
        files: &'job mut SourceFiles<'_>,
    ) -> Result<TexEngine<'job>, String> {
        let mut engine = self
            .format
            .start_job_with_provider(text, &profile.root.to_string_lossy(), files)
            .map_err(|error| error.message)?;
        engine
            .set_execution_token_budget(profile.tokens)
            .map_err(str::to_owned)?;
        engine
            .enable_source_typesetting()
            .map_err(|error| error.message)?;
        Ok(engine)
    }
}

pub(super) struct SourceFiles<'a> {
    inner: LocalFiles,
    context: &'a Context,
}

impl SourceFiles<'_> {
    pub(super) fn paint(
        &mut self,
        job: &mut SourceExecution,
        data: &SourceRenderData,
        options: &SourcePaintOptions,
    ) -> Result<SourcePaint, SourcePaintError> {
        paint_source(
            job,
            data,
            options,
            &mut self.inner,
            LocalFiles::read_pdf_resource,
        )
    }

    pub(super) fn validate_outputs(
        &mut self,
        map: &SourceMap,
        primary: &Path,
    ) -> Result<latech_host::ValidatedOutputs, String> {
        if self.context.protects(primary) {
            return Err("PDF output would overwrite the selected format or search index".into());
        }
        for file in &map.generated_files {
            if self.context.protects(Path::new(&file.path)) {
                return Err(
                    "generated output would overwrite the selected format or search index".into(),
                );
            }
            if !self.inner.managed_output(&file.path)? {
                return Err(format!(
                    "generated output {:?} requires a managedOutputs grant",
                    file.path
                ));
            }
        }
        latech_host::validate_outputs(map, Some(primary))
    }
}

impl InputProvider for SourceFiles<'_> {
    fn job_clock(&self) -> Option<latech_core::JobClock> {
        self.inner.job_clock()
    }
    fn output_path(&mut self, root: &str, requested: &str) -> Result<String, String> {
        let path = self.inner.output_path(root, requested)?;
        if self.context.protects(Path::new(&path)) {
            return Err(
                "diagnostic output would overwrite the selected format or search index".into(),
            );
        }
        Ok(path)
    }
    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        self.inner.managed_output(path)
    }
    fn load(&mut self, parent: &str, requested: &str) -> Result<latech_core::InputSource, String> {
        self.inner.load(parent, requested)
    }
    fn try_load(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::InputSource>, String> {
        self.inner.try_load(parent, requested)
    }
    fn try_load_source(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::InputSnapshot>, String> {
        self.inner.try_load_source(parent, requested)
    }
    fn try_load_read_stream(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::InputSnapshot>, String> {
        self.inner.try_load_read_stream(parent, requested)
    }
    fn load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<latech_core::BinaryInputSource, String> {
        self.inner.load_binary(parent, requested)
    }
    fn try_load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::BinaryInputSource>, String> {
        self.inner.try_load_binary(parent, requested)
    }
    fn try_load_file_bytes(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::BinaryInputSource>, String> {
        self.inner.try_load_file_bytes(parent, requested)
    }
    fn file_size(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<latech_core::BinaryFileInfo>, String> {
        self.inner.file_size(parent, requested)
    }
}

fn clipped(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit.saturating_sub(3);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn configuration(message: &str) -> Diagnostic {
    Diagnostic {
        range: Range::new(Position::new(0, 0), Position::new(0, 0)),
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(NumberOrString::String("C0003".into())),
        source: Some("latech source configuration".into()),
        message: clipped(message, MAX_MESSAGE_BYTES),
        ..Diagnostic::default()
    }
}

fn notice(message: String) -> Diagnostic {
    Diagnostic {
        severity: Some(DiagnosticSeverity::WARNING),
        code: Some(NumberOrString::String("C0002".into())),
        source: Some("latech source kernel".into()),
        message,
        ..Diagnostic::default()
    }
}

pub(super) fn diagnostic(
    locations: &mut ExecutionLocations<'_>,
    error: &CompileError,
    warning: bool,
    anchor_root: bool,
) -> (Uri, Diagnostic) {
    let map = locations.map;
    let main = map.main_source().map_or(0, |source| source.span.start);
    let mut notes = Vec::new();
    let mut frozen = 0;
    // Frozen initialization locations must not masquerade as current editor
    // text. Keep their existence explicit without linking stale byte ranges.
    for note in error.notes.iter().take(128) {
        if note.span.start < main {
            frozen += 1;
            continue;
        }
        if notes.len() < MAX_RELATED
            && map
                .locate(note.span)
                .is_some_and(|(file, _)| file.path.len() <= MAX_PATH_BYTES)
        {
            notes.push(TraceNote {
                span: note.span,
                message: clipped(&note.message, 1024),
            });
        }
    }
    let mut message = clipped(&error.message, MAX_MESSAGE_BYTES);
    if frozen != 0 {
        message.push_str(&format!("\n{frozen} related locations refer to immutable initialization snapshots in the selected format."));
    }
    if error.notes.len() > notes.len() + frozen {
        message.push_str("\nFurther related execution context omitted by the diagnostic quota.");
    }
    let error = CompileError {
        span: if error.span.start < main {
            map.main_origin().span
        } else {
            error.span
        },
        message,
        notes,
    };
    let (uri, mut diagnostic) = execution_diagnostic(locations, &error, warning, anchor_root);
    diagnostic.source = Some("latech source kernel".into());
    (uri, diagnostic)
}
