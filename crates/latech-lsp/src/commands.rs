//! Explicit PDF commands retain bounded buffer snapshots and publish in FIFO
//! order. Cancellation and the start of publication share one phase transition.
use super::*;
use latech_host::{PrimaryOutput, ValidatedOutputs};
use latech_lsp_wire::RequestId;
use latech_pdf::{SourcePaintError, execute_source};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    Cancelled,
    Publishing,
    Finished,
}

struct Job {
    id: RequestId,
    snapshot: Snapshot,
    phase: Arc<Mutex<Phase>>,
}

enum Work {
    Compile(Job),
    RefreshSource,
}

#[derive(Default)]
struct Pending {
    jobs: HashMap<RequestId, (usize, Arc<Mutex<Phase>>)>,
    bytes: usize,
    source_refresh_queued: bool,
}

pub(super) struct Worker {
    sender: mpsc::SyncSender<Work>,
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

fn checkpoint(phase: &Mutex<Phase>) -> Result<(), (i32, String)> {
    if *phase.lock().expect("command phase lock") == Phase::Cancelled {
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
        // A coalesced profile refresh has a slot even when all job slots are reserved.
        let (sender, receiver) = mpsc::sync_channel::<Work>(MAX_JOBS + 1);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let active = Arc::clone(&pending);
        let profiles = compiler.clone();
        let thread = thread::spawn(move || {
            let mut sources = source_profile::Cache::default();
            while let Ok(work) = receiver.recv() {
                let job = match work {
                    Work::Compile(job) => job,
                    Work::RefreshSource => {
                        active
                            .lock()
                            .expect("command pending lock")
                            .source_refresh_queued = false;
                        sources.retain(profiles.source_revision());
                        continue;
                    }
                };
                let result = execute(&job.snapshot, &font, &job.phase, &profiles, &mut sources);
                let result = {
                    let mut phase = job.phase.lock().expect("command phase lock");
                    let result = if *phase == Phase::Cancelled {
                        Err(cancelled())
                    } else {
                        result
                    };
                    *phase = Phase::Finished;
                    result
                };
                drop(job.snapshot);
                // Release this job's reservation before replying. A client may
                // reuse its numeric or string request ID after that response.
                let mut state = active.lock().expect("command pending lock");
                let (bytes, _) = state.jobs.remove(&job.id).expect("active command job");
                state.bytes -= bytes;
                drop(state);
                let response = match result {
                    Ok(value) => Response::new_ok(job.id, value),
                    Err((code, message)) => Response::new_err(job.id, code, message),
                };
                if !respond(response) {
                    break;
                }
            }
        });
        Self {
            sender,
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
        if state.jobs.contains_key(&request.id) {
            return Err(fail((
                ErrorCode::InvalidRequest as i32,
                "request ID already has an active PDF command".into(),
            )));
        }
        if state.jobs.len() >= MAX_JOBS || snapshot.bytes > MAX_PENDING_BYTES - state.bytes {
            return Err(fail((
                ErrorCode::RequestFailed as i32,
                "PDF command queue is full; wait for an outstanding command to finish".into(),
            )));
        }
        let phase = Arc::new(Mutex::new(Phase::Running));
        state.bytes += snapshot.bytes;
        state
            .jobs
            .insert(request.id.clone(), (snapshot.bytes, Arc::clone(&phase)));
        match self.sender.try_send(Work::Compile(Job {
            id: request.id.clone(),
            snapshot,
            phase,
        })) {
            Ok(()) => Ok(()),
            Err(error) => {
                let (bytes, _) = state
                    .jobs
                    .remove(&request.id)
                    .expect("reserved command job");
                state.bytes -= bytes;
                Err(fail((
                    ErrorCode::RequestFailed as i32,
                    format!("PDF command worker unavailable: {error}"),
                )))
            }
        }
    }

    pub(super) fn refresh_source(&self) {
        let mut state = self.pending.lock().expect("command pending lock");
        if !state.source_refresh_queued && self.sender.try_send(Work::RefreshSource).is_ok() {
            state.source_refresh_queued = true;
        }
    }

    pub(super) fn cancel(&self, params: &Value) {
        let Some(id) = params.get("id").and_then(RequestId::from_value) else {
            return;
        };
        let phase = self
            .pending
            .lock()
            .expect("command pending lock")
            .jobs
            .get(&id)
            .map(|(_, phase)| Arc::clone(phase));
        if let Some(phase) = phase {
            let mut phase = phase.lock().expect("command phase lock");
            if *phase == Phase::Running {
                *phase = Phase::Cancelled;
            }
        }
    }

    pub(super) fn cancel_all(&self) {
        let state = self.pending.lock().expect("command pending lock");
        for (_, phase) in state.jobs.values() {
            let mut phase = phase.lock().expect("command phase lock");
            if *phase == Phase::Running {
                *phase = Phase::Cancelled;
            }
        }
    }

    pub(super) fn stop(self) -> Result<(), std::io::Error> {
        drop(self.sender);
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

fn begin_publication(phase: &Mutex<Phase>) -> Result<(), (i32, String)> {
    let mut state = phase.lock().expect("command phase lock");
    if *state == Phase::Cancelled {
        return Err(cancelled());
    }
    *state = Phase::Publishing;
    Ok(())
}

fn execute(
    snapshot: &Snapshot,
    font: &Font<'_>,
    phase: &Mutex<Phase>,
    compiler: &CompileQueue,
    sources: &mut source_profile::Cache,
) -> CommandResult {
    checkpoint(phase)?;
    let compiled = match &snapshot.target {
        Target::Article(input) => {
            let compiled = compile_article(snapshot, input.as_deref(), font, phase)?;
            begin_publication(phase)?;
            compiled
        }
        Target::Source(profile) => {
            let check = || {
                checkpoint(phase)?;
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
                        begin_publication(phase)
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
    phase: &Mutex<Phase>,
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
    checkpoint(phase)?;
    let interrupted = || checkpoint(phase).is_err();
    let result =
        compile_with_cancellation(&snapshot.text, &name, font, &mut files, Some(&interrupted));
    checkpoint(phase)?;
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
    checkpoint(phase)?;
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
