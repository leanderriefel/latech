//! Explicit PDF commands retain bounded buffer snapshots and publish in FIFO
//! order. Cancellation and the start of publication share one phase transition.
use super::*;
use latech_host::{PrimaryOutput, ValidatedOutputs};
use latech_lsp_wire::RequestId;
use latech_pdf::{SourcePaintError, execute_source};
use std::collections::VecDeque;

const MAX_JOBS: usize = 8;
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PENDING_BYTES: usize = 64 * 1024 * 1024;
type CommandResult = Result<Value, (i32, String)>;

struct Snapshot {
    uri: Uri,
    text: Arc<str>,
    version: i32,
    target: Target,
    output: PathBuf,
    overlays: Vec<(PathBuf, Arc<str>)>,
    bytes: usize,
}

enum Target {
    Article(Option<PathBuf>),
    Source(Arc<source_profile::Profile>),
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Running(RequestId),
    Cancelled,
    Publishing(RequestId),
}

#[derive(Default)]
struct Pending {
    jobs: VecDeque<(RequestId, Snapshot)>,
    active: Phase,
    bytes: usize,
    source_refresh_queued: bool,
}

impl Pending {
    fn start_next(&mut self) -> Option<Snapshot> {
        let (id, snapshot) = self.jobs.pop_front()?;
        self.active = Phase::Running(id);
        Some(snapshot)
    }

    fn finish(&mut self, bytes: usize) -> Option<RequestId> {
        self.bytes -= bytes;
        match std::mem::take(&mut self.active) {
            Phase::Running(id) | Phase::Publishing(id) => Some(id),
            Phase::Cancelled => None,
            Phase::Idle => unreachable!(),
        }
    }
}

pub(super) struct Worker {
    wake: mpsc::SyncSender<()>,
    pending: Arc<Mutex<Pending>>,
    thread: thread::JoinHandle<()>,
    compiler: CompileQueue,
}

fn cancelled() -> (i32, String) {
    (
        ErrorCode::RequestCanceled as i32,
        "PDF compilation cancelled before publication".into(),
    )
}

fn checkpoint(pending: &Mutex<Pending>) -> Result<(), (i32, String)> {
    if matches!(
        pending.lock().expect("command pending lock").active,
        Phase::Cancelled
    ) {
        Err(cancelled())
    } else {
        Ok(())
    }
}

impl Worker {
    pub(super) fn new(
        font: Arc<Font<'static>>,
        compiler: CompileQueue,
        respond: impl Fn(Response) -> bool + Send + 'static,
    ) -> Self {
        let (wake, receiver) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let active = Arc::clone(&pending);
        let profiles = compiler.clone();
        let thread = thread::spawn(move || {
            let mut sources = source_profile::Cache::default();
            loop {
                let (refresh, snapshot) = {
                    let mut state = active.lock().expect("command pending lock");
                    (
                        std::mem::take(&mut state.source_refresh_queued),
                        state.start_next(),
                    )
                };
                if refresh {
                    sources.retain(profiles.source_revision());
                }
                let Some(snapshot) = snapshot else {
                    if receiver.recv().is_err() {
                        break;
                    }
                    continue;
                };
                let result = execute(&snapshot, &font, &active, &profiles, &mut sources);
                let bytes = snapshot.bytes;
                drop(snapshot);
                let id = active.lock().expect("command pending lock").finish(bytes);
                let Some(id) = id else {
                    continue;
                };
                let response = match result {
                    Ok(value) => Response::new_ok(id, value),
                    Err((code, message)) => Response::new_err(id, code, message),
                };
                if !respond(response) {
                    break;
                }
            }
        });
        Self {
            wake,
            pending,
            thread,
            compiler,
        }
    }

    pub(super) fn submit(
        &self,
        documents: &HashMap<String, Document>,
        request: Request,
    ) -> Result<(), Response> {
        let fail = |(code, message)| Response::new_err(request.id.clone(), code, message);
        let snapshot = prepare(documents, &request.params, &self.compiler).map_err(fail)?;
        let mut state = self.pending.lock().expect("command pending lock");
        if matches!(&state.active, Phase::Running(id) | Phase::Publishing(id) if *id == request.id)
            || state.jobs.iter().any(|(id, _)| *id == request.id)
        {
            return Err(fail((
                ErrorCode::InvalidRequest as i32,
                "request ID already has an active PDF command".into(),
            )));
        }
        let outstanding = state.jobs.len() + usize::from(!matches!(state.active, Phase::Idle));
        if outstanding >= MAX_JOBS || snapshot.bytes > MAX_PENDING_BYTES - state.bytes {
            return Err(fail((
                ErrorCode::RequestFailed as i32,
                "PDF command queue is full; wait for an outstanding command to finish".into(),
            )));
        }
        if let Err(mpsc::TrySendError::Disconnected(())) = self.wake.try_send(()) {
            return Err(fail((
                ErrorCode::RequestFailed as i32,
                "PDF command worker unavailable".into(),
            )));
        }
        state.bytes += snapshot.bytes;
        state.jobs.push_back((request.id, snapshot));
        Ok(())
    }

    pub(super) fn refresh_source(&self) {
        let mut state = self.pending.lock().expect("command pending lock");
        state.source_refresh_queued = true;
        let _ = self.wake.try_send(());
    }

    pub(super) fn cancel(&self, params: &Value) -> Option<Response> {
        let id = params.get("id").and_then(RequestId::from_value)?;
        self.cancel_matching(|candidate| candidate == &id).pop()
    }

    pub(super) fn cancel_all(&self) -> Vec<Response> {
        self.cancel_matching(|_| true)
    }

    fn cancel_matching(&self, matches: impl Fn(&RequestId) -> bool) -> Vec<Response> {
        let mut replies = Vec::new();
        let mut cancel = |id: &RequestId| {
            let (code, message) = cancelled();
            replies.push(Response::new_err(id.clone(), code, message));
        };
        let mut state = self.pending.lock().expect("command pending lock");
        if let Phase::Running(id) = &state.active
            && matches(id)
        {
            cancel(id);
            // The ID can be reused after our reply. The worker keeps its slot
            // and byte reservation until it drops the interrupted snapshot.
            state.active = Phase::Cancelled;
        }
        let Pending { jobs, bytes, .. } = &mut *state;
        jobs.retain(|(id, snapshot)| {
            if matches(id) {
                cancel(id);
                *bytes -= snapshot.bytes;
                return false;
            }
            true
        });
        replies
    }

    pub(super) fn stop(self) -> Result<(), std::io::Error> {
        drop(self.wake);
        self.thread
            .join()
            .map_err(|_| std::io::Error::other("PDF command worker panicked"))
    }
}

fn prepare(
    documents: &HashMap<String, Document>,
    params: &Value,
    compiler: &CompileQueue,
) -> Result<Snapshot, (i32, String)> {
    if params.get("command").and_then(Value::as_str) != Some("latech.compile") {
        return Err((ErrorCode::InvalidParams as i32, "unknown command".into()));
    }
    let argument = params
        .get("arguments")
        .and_then(Value::as_array)
        .filter(|arguments| arguments.len() == 1)
        .and_then(|arguments| arguments.first())
        .ok_or((
            ErrorCode::InvalidParams as i32,
            "expected one {uri, output} argument".into(),
        ))?;
    let source_uri = argument
        .get("uri")
        .and_then(Value::as_str)
        .ok_or((ErrorCode::InvalidParams as i32, "missing source uri".into()))?;
    let output = argument.get("output").and_then(Value::as_str).ok_or((
        ErrorCode::InvalidParams as i32,
        "missing output path".into(),
    ))?;
    let document = documents.get(source_uri).ok_or((
        ErrorCode::InvalidParams as i32,
        "source document is not open".into(),
    ))?;
    let output = output_path(output).map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    if source_uri
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("file:"))
    {
        let input =
            file_uri_path(source_uri).map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
        if same_path(&input, &output) {
            return Err((
                ErrorCode::InvalidParams as i32,
                "output path refers to the source file".into(),
            ));
        }
    }
    let uri: Uri = source_uri
        .parse()
        .map_err(|_| (ErrorCode::InvalidParams as i32, "invalid source uri".into()))?;
    let input = file_uri_path(source_uri).ok();
    let target = compiler
        .source_profile(source_uri)
        .map_or(Target::Article(input), Target::Source);
    let mut bytes = document.text.len();
    let mut overlays = Vec::new();
    for (uri, doc) in documents {
        if let Ok(path) = file_uri_path(uri) {
            if !Arc::ptr_eq(&doc.text, &document.text) {
                bytes = bytes.checked_add(doc.text.len()).ok_or((
                    ErrorCode::RequestFailed as i32,
                    "PDF buffer snapshot size overflow".into(),
                ))?;
            }
            overlays.push((path, Arc::clone(&doc.text)));
        }
    }
    if bytes > MAX_SNAPSHOT_BYTES {
        return Err((
            ErrorCode::RequestFailed as i32,
            "PDF buffer snapshot exceeds 16 MiB".into(),
        ));
    }
    Ok(Snapshot {
        uri,
        text: Arc::clone(&document.text),
        version: document.version,
        target,
        output,
        overlays,
        bytes,
    })
}

struct Compiled {
    pdf: Vec<u8>,
    pages: usize,
    map: SourceMap,
    outputs: ValidatedOutputs,
}

fn source_changed() -> (i32, String) {
    (
        ErrorCode::ContentModified as i32,
        "source profile changed before PDF publication".into(),
    )
}

fn begin_publication(pending: &Mutex<Pending>) -> Result<(), (i32, String)> {
    let mut state = pending.lock().expect("command pending lock");
    match &state.active {
        Phase::Running(id) => {
            state.active = Phase::Publishing(id.clone());
            Ok(())
        }
        Phase::Cancelled => Err(cancelled()),
        Phase::Idle | Phase::Publishing(_) => unreachable!(),
    }
}

fn execute(
    snapshot: &Snapshot,
    font: &Font<'_>,
    pending: &Mutex<Pending>,
    compiler: &CompileQueue,
    sources: &mut source_profile::Cache,
) -> CommandResult {
    checkpoint(pending)?;
    let compiled = match &snapshot.target {
        Target::Article(input) => {
            let compiled = compile_article(snapshot, input.as_deref(), font, pending)?;
            begin_publication(pending)?;
            compiled
        }
        Target::Source(profile) => {
            let check = || {
                checkpoint(pending)?;
                compiler
                    .with_current_source(profile, || ())
                    .ok_or_else(source_changed)
            };
            check()?;
            let compiled = compile_source(snapshot, profile, sources, check);
            // Profile revocation and cancellation both race against the start
            // of publication. Neither lock covers filesystem operations.
            compiler
                .with_current_source(profile, || {
                    if compiled.is_ok() {
                        begin_publication(pending)
                    } else {
                        Ok(())
                    }
                })
                .ok_or_else(source_changed)??;
            compiled?
        }
    };
    let Compiled {
        pdf,
        pages,
        map,
        outputs,
    } = compiled;
    let warnings = outputs
        .publish(&map, Some(PrimaryOutput::First(&pdf)))
        .map_err(|error| internal(error.to_string()))?;
    result(snapshot, pages, pdf.len(), &map, warnings)
}

fn compile_article(
    snapshot: &Snapshot,
    input: Option<&Path>,
    font: &Font<'_>,
    pending: &Mutex<Pending>,
) -> Result<Compiled, (i32, String)> {
    let output = &snapshot.output;
    let name = input.map_or_else(
        || snapshot.uri.as_str().to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    let mut files =
        latech_host::LocalFiles::new(input.and_then(Path::parent).unwrap_or(Path::new(".")));
    for (path, text) in &snapshot.overlays {
        files
            .overlay(path, text.to_string())
            .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    }
    checkpoint(pending)?;
    let interrupted = || checkpoint(pending).is_err();
    let result =
        compile_with_cancellation(&snapshot.text, &name, font, &mut files, Some(&interrupted));
    checkpoint(pending)?;
    let layout = result.map_err(|failure| {
        let at = failure
            .source_map
            .locate_display(failure.error.span)
            .and_then(|(file, span)| {
                Some((
                    file.path.as_str(),
                    LineIndex::new(&file.text).position(span.start)?,
                ))
            })
            .map_or(String::new(), |(path, pos)| {
                format!(" at {path}:{}:{}", pos.line + 1, pos.character + 1)
            });
        (
            ErrorCode::InternalError as i32,
            format!("compile failed{at}: {}", failure.error.message),
        )
    })?;
    let outputs = latech_host::validate_outputs(&layout.source_map, Some(output))
        .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    checkpoint(pending)?;
    let pdf = latech_pdf::render(&layout, font)
        .map_err(|error| internal(format!("PDF rendering failed: {error}")))?;
    Ok(Compiled {
        pdf,
        pages: layout.pages.len(),
        map: layout.source_map,
        outputs,
    })
}

fn internal(message: String) -> (i32, String) {
    (ErrorCode::InternalError as i32, message)
}

fn source_error(root: &Uri, map: &SourceMap, error: &CompileError) -> (i32, String) {
    let mut locations = ExecutionLocations::new(root, map);
    let (uri, diagnostic) = source_profile::diagnostic(&mut locations, error, false, false);
    internal(format!(
        "source compile failed at {}:{}:{}: {}",
        uri.as_str(),
        diagnostic.range.start.line + 1,
        diagnostic.range.start.character + 1,
        diagnostic.message,
    ))
}

fn compile_source(
    snapshot: &Snapshot,
    profile: &source_profile::Profile,
    sources: &mut source_profile::Cache,
    check: impl Fn() -> Result<(), (i32, String)>,
) -> Result<Compiled, (i32, String)> {
    let context = sources
        .context(profile)
        .map_err(|error| internal(format!("loading source profile failed: {error}")))?;
    check()?;
    let mut files = context
        .files(profile, &snapshot.overlays)
        .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    check()?;
    let (mut job, data) = {
        let interrupted = || check().is_err();
        let mut engine = context
            .start_job(profile, &snapshot.text, &mut files)
            .map_err(|error| internal(format!("starting source compilation failed: {error}")))?;
        engine.set_cancellation_check(&interrupted);
        let execution = execute_source(&mut engine);
        check()?;
        let mut job = execution
            .map_err(|failure| source_error(&snapshot.uri, &failure.source_map, &failure.error))?;
        if job.diagnostics != 0 {
            return Err(internal(format!(
                "source execution reported {} TeX diagnostics",
                job.diagnostics
            )));
        }
        let data = job
            .prepare_render_data(&engine)
            .map_err(|error| source_error(&snapshot.uri, &job.map, &error))?;
        (job, data)
    };
    check()?;
    let painted = files
        .paint(&mut job, &data, &profile.paint)
        .map_err(|error| match error {
            SourcePaintError::Font(message) => internal(format!("font binding failed: {message}")),
            SourcePaintError::Pdf {
                message,
                origin: Some(origin),
            } => source_error(&snapshot.uri, &job.map, &job.map.error(origin, message)),
            SourcePaintError::Pdf {
                message,
                origin: None,
            } => internal(format!("PDF rendering failed: {message}")),
        })?;
    check()?;
    context.record_format(&mut job.map);
    let outputs = files
        .validate_outputs(&job.map, &snapshot.output)
        .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    Ok(Compiled {
        pdf: painted.pdf,
        pages: job.pages.pages().len(),
        map: job.map,
        outputs,
    })
}

fn result(
    snapshot: &Snapshot,
    pages: usize,
    bytes: usize,
    map: &SourceMap,
    publication_warnings: Vec<String>,
) -> CommandResult {
    let root = &snapshot.uri;
    let mut locations = ExecutionLocations::new(root, map);
    let mut locate_notice = |notice: &CompileError| match &snapshot.target {
        Target::Article(_) => execution_diagnostic(&mut locations, notice, true, false),
        Target::Source(_) => source_profile::diagnostic(&mut locations, notice, true, false),
    };
    let warnings: Vec<_> = map
        .warnings
        .iter()
        .map(|warning| {
            let (uri, diagnostic) = locate_notice(warning);
            json!({"uri": uri, "diagnostic": diagnostic})
        })
        .collect();
    let log_messages: Vec<_> = map
        .log_messages
        .iter()
        .map(|message| {
            let (uri, mut diagnostic) = locate_notice(&message.diagnostic);
            diagnostic.severity = Some(DiagnosticSeverity::INFORMATION);
            diagnostic.code = Some(NumberOrString::String("C0004".into()));
            json!({"uri": uri, "diagnostic": diagnostic})
        })
        .collect();
    let canonical = fs::canonicalize(&snapshot.output).unwrap_or_else(|_| snapshot.output.clone());
    let sources: Vec<_> = map
        .sources
        .iter()
        .enumerate()
        .map(|(index, file)| {
            json!({"path": file.path, "uri": if file.path.starts_with("latech:") {
                file.path.clone()
            } else {
                output_uri(Path::new(&file.path))
            }, "role": if map.stream_sources.contains(&index) { "stream" }
                else if map.generated_sources.contains(&index) { "generated" }
                else { "executed" }, "managed": map.managed_sources.contains(&index)})
        })
        .collect();
    let binary_sources: Vec<_> = map
        .binary_sources
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let location = locations.location(file.loaded_from.span);
            json!({"path": file.path, "uri": output_uri(Path::new(&file.path)),
            "byteLength": file.byte_len, "loadedFrom": location,
            "expansion": file.loaded_from.expansion,
            "metadataOnly": map.metadata_sources.contains(&index),
            "managed": map.is_managed_binary_source(index)})
        })
        .collect();
    let generated_files: Vec<_> = map
        .generated_files
        .iter()
        .map(|file| {
            json!({"path": file.path, "uri": output_uri(Path::new(&file.path)), "text": file.text,
            "origin": locations.location(file.origin.span),
            "expansion": file.origin.expansion})
        })
        .collect();
    let mut result = json!({"uri": output_uri(&canonical), "sourceUri": root.as_str(), "sourceVersion": snapshot.version,
        "pages": pages, "bytes": bytes, "warnings": warnings, "logMessages": log_messages,
        "mainSource": map.main_source, "binaryMain": map.binary_main,
        "sources": sources, "binarySources": binary_sources, "generatedFiles": generated_files});
    if !publication_warnings.is_empty() {
        result
            .as_object_mut()
            .ok_or_else(|| internal("could not construct the compile result".into()))?
            .insert("publicationWarnings".into(), json!(publication_warnings))
            .map_err(|error| internal(format!("could not report publication warnings: {error}")))?;
    }
    Ok(result)
}
