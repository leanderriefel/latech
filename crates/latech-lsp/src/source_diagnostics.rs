//! One explicit source-kernel diagnostic profile. Only plain paths/options cross
//! worker queues; decoded Rc formats and search indexes stay on the worker.
use super::*;
use latech_core::{InputProvider, TexFormat, TraceNote};
use latech_host::{LocalFiles, TexLiveTree};
use std::{io::Read, rc::Rc};

const MAX_PROFILE_BYTES: usize = 64 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const MAX_JOB_TOKENS: usize = 16_000_000;
const MAX_NOTICES: usize = 64;
const MAX_RELATED: usize = 8;
const MAX_MESSAGE_BYTES: usize = 4096;

#[derive(Clone)]
pub(super) struct Profile {
    revision: u64,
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
        if self
            .profile
            .as_ref()
            .is_none_or(|current| !Arc::ptr_eq(current, expected))
        {
            return Ok(false);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("source profile revision exhausted")?;
        let mut profile = (**expected).clone();
        profile.revision = revision;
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
    if value.is_empty() || value.len() > MAX_PATH_BYTES || value.contains('\0') {
        return Err("source profile paths must contain 1..4096 non-NUL UTF-8 bytes".into());
    }
    *bytes = bytes
        .checked_add(value.len())
        .ok_or("source profile byte accounting overflow")?;
    if *bytes > MAX_PROFILE_BYTES {
        return Err("source profile options exceed 64 KiB".into());
    }
    Ok(value)
}

fn paths(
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

struct Context {
    format: TexFormat,
    identity: String,
    roots: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
    protected: Vec<PathBuf>,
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
        *profile
            .watch_paths
            .lock()
            .expect("source watch identity lock") = watched;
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
        // The codec has validated this native envelope. Retain its ABI and
        // integrity identity as metadata, never its process-local graph IDs.
        let identity = bytes
            .get(12..68)
            .ok_or("native format identity is unavailable")?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut roots = Vec::new();
        for root in &profile.roots {
            let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
            if !root.is_dir() {
                return Err("includeDirectories requires directories".into());
            }
            roots.push(root);
        }
        let mut protected = vec![path];
        let mut trees = Vec::new();
        for tree in &profile.trees {
            let tree = Rc::new(TexLiveTree::from_directory(tree)?);
            protected.push(tree.root().join("ls-R"));
            trees.push(tree);
        }
        Ok(Self {
            format,
            identity,
            roots,
            trees,
            protected,
        })
    }
}

/// Exactly one worker-local decoded context, including a cached load failure.
#[derive(Default)]
pub(super) struct Cache {
    entry: Option<(u64, Result<Context, String>)>,
}

pub(super) struct Report {
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) revision: u64,
    pub(super) identity: Option<String>,
    pub(super) input_mode: Option<&'static str>,
    pub(super) succeeded: bool,
    pub(super) pages: usize,
    pub(super) omitted: usize,
}

impl Cache {
    pub(super) fn clear(&mut self) {
        self.entry = None;
    }

    pub(super) fn diagnose(&mut self, job: &CompileJob, profile: &Profile) -> Report {
        if self
            .entry
            .as_ref()
            .is_none_or(|(revision, _)| *revision != profile.revision)
        {
            self.entry = Some((profile.revision, Context::load(profile)));
        }
        let context = match &self.entry.as_ref().expect("loaded source context").1 {
            Ok(context) => context,
            Err(error) => return Report::configuration(profile, error),
        };
        match run(job, profile, context) {
            Ok((map, error, pages, reports)) => {
                let mut diagnostics: Vec<_> = map
                    .warnings
                    .iter()
                    .take(MAX_NOTICES)
                    .map(|warning| diagnostic(&job.uri, &map, warning, true))
                    .collect();
                let omitted = map.warnings.len().saturating_sub(MAX_NOTICES);
                if omitted != 0 {
                    diagnostics.push(notice(format!(
                        "{omitted} further source compiler notices omitted by the diagnostic quota"
                    )));
                }
                if let Some(error) = &error {
                    diagnostics.push(diagnostic(&job.uri, &map, error, false));
                }
                Report {
                    diagnostics,
                    revision: profile.revision,
                    identity: Some(context.identity.clone()),
                    input_mode: Some(match context.format.input_mode() {
                        latech_core::TexInputMode::Unicode => "unicode",
                        latech_core::TexInputMode::ClassicBytes => "classic-bytes",
                    }),
                    succeeded: error.is_none() && reports == 0,
                    pages,
                    omitted,
                }
            }
            Err(error) => Report::configuration(profile, &error),
        }
    }
}

impl Report {
    pub(super) fn configuration(profile: &Profile, error: &str) -> Self {
        Self {
            diagnostics: vec![configuration(error)],
            revision: profile.revision,
            identity: None,
            input_mode: None,
            succeeded: false,
            pages: 0,
            omitted: 0,
        }
    }
}

type ExecutedDiagnostics = (SourceMap, Option<CompileError>, usize, usize);

fn run(
    job: &CompileJob,
    profile: &Profile,
    context: &Context,
) -> Result<ExecutedDiagnostics, String> {
    let parent = profile
        .root
        .parent()
        .ok_or("source diagnostic root has no parent")?;
    let mut files = LocalFiles::new(parent);
    for root in &context.roots {
        files.add_root(root.clone());
    }
    for tree in &context.trees {
        files.add_texmf_tree(Rc::clone(tree));
    }
    let mut overlays = HashMap::<String, Arc<str>>::new();
    for (path, text) in &job.overlays {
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
    let mut files = DiagnosticFiles {
        inner: files,
        protected: &context.protected,
    };
    let mut engine = context
        .format
        .start_job_with_provider(&job.text, &profile.root.to_string_lossy(), &mut files)
        .map_err(|error| error.message)?;
    engine
        .set_execution_token_budget(profile.tokens)
        .map_err(str::to_owned)?;
    engine
        .enable_source_typesetting()
        .map_err(|error| error.message)?;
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

/// Diagnostic execution stages ordinary TeX outputs but never publishes them.
/// Format/index inputs cannot even become staged output destinations.
struct DiagnosticFiles<'a> {
    inner: LocalFiles,
    protected: &'a [PathBuf],
}

impl InputProvider for DiagnosticFiles<'_> {
    fn job_clock(&self) -> Option<latech_core::JobClock> {
        self.inner.job_clock()
    }
    fn output_path(&mut self, root: &str, requested: &str) -> Result<String, String> {
        let path = self.inner.output_path(root, requested)?;
        if self
            .protected
            .iter()
            .any(|protected| same_path(protected, Path::new(&path)))
        {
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

fn diagnostic(root: &Uri, map: &SourceMap, error: &CompileError, warning: bool) -> Diagnostic {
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
    let mut diagnostic = execution_diagnostic(root, map, &error, warning, true).1;
    diagnostic.source = Some("latech source kernel".into());
    diagnostic
}
