//! Explicit PDF commands retain bounded buffer snapshots and publish in FIFO
//! order. Cancellation and the start of publication share one phase transition.
use super::*;
use latech_lsp_wire::RequestId;

const MAX_JOBS: usize = 8;
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PENDING_BYTES: usize = 64 * 1024 * 1024;
type CommandResult = Result<Value, (i32, String)>;

struct Snapshot {
    uri: Uri,
    text: Arc<str>,
    version: i32,
    input: Option<PathBuf>,
    output: PathBuf,
    overlays: Vec<(PathBuf, Arc<str>)>,
    bytes: usize,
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

#[derive(Default)]
struct Pending {
    jobs: HashMap<RequestId, (usize, Arc<Mutex<Phase>>)>,
    bytes: usize,
}

pub(super) struct Worker {
    sender: mpsc::SyncSender<Job>,
    pending: Arc<Mutex<Pending>>,
    thread: thread::JoinHandle<()>,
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
        respond: impl Fn(Response) -> bool + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Job>(MAX_JOBS);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let active = Arc::clone(&pending);
        let thread = thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                let result = execute(&job.snapshot, &font, &job.phase);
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
        }
    }

    pub(super) fn submit(
        &self,
        documents: &HashMap<String, Document>,
        request: Request,
    ) -> Result<(), Response> {
        let fail = |(code, message)| Response::new_err(request.id.clone(), code, message);
        let snapshot = prepare(documents, &request.params).map_err(fail)?;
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
        match self.sender.try_send(Job {
            id: request.id.clone(),
            snapshot,
            phase,
        }) {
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
        self.cancel_all();
        drop(self.sender);
        self.thread
            .join()
            .map_err(|_| std::io::Error::other("PDF command worker panicked"))
    }
}

fn prepare(
    documents: &HashMap<String, Document>,
    params: &Value,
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
        input,
        output,
        overlays,
        bytes,
    })
}

fn execute(snapshot: &Snapshot, font: &Font<'_>, phase: &Mutex<Phase>) -> CommandResult {
    checkpoint(phase)?;
    let source_uri = snapshot.uri.as_str();
    let input = &snapshot.input;
    let output = &snapshot.output;
    let name = input.as_ref().map_or_else(
        || source_uri.to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    let mut files = latech_host::LocalFiles::new(
        input
            .as_ref()
            .and_then(|p| p.parent())
            .unwrap_or(Path::new(".")),
    );
    for (path, text) in &snapshot.overlays {
        files
            .overlay(path, text.to_string())
            .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    }
    checkpoint(phase)?;
    let layout =
        compile_with_provider(&snapshot.text, &name, font, &mut files).map_err(|failure| {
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
    checkpoint(phase)?;
    latech_host::validate_outputs(&layout.source_map, Some(output))
        .map_err(|error| (ErrorCode::InvalidParams as i32, error))?;
    checkpoint(phase)?;
    let pdf = latech_pdf::render(&layout, font).map_err(|error| {
        (
            ErrorCode::InternalError as i32,
            format!("PDF rendering failed: {error}"),
        )
    })?;
    {
        let mut state = phase.lock().expect("command phase lock");
        if *state == Phase::Cancelled {
            return Err(cancelled());
        }
        // Cancellation after this transition cannot claim that published files
        // were preserved. No mutex stays locked during filesystem operations.
        *state = Phase::Publishing;
    }
    latech_host::write_output(output, &pdf).map_err(|error| {
        (
            ErrorCode::InternalError as i32,
            format!("writing {} failed: {error}", output.display()),
        )
    })?;
    latech_host::write_generated_files(&layout.source_map).map_err(|error| {
        (
            ErrorCode::InternalError as i32,
            format!("writing generated files failed: {error}"),
        )
    })?;
    let root = &snapshot.uri;
    let warnings: Vec<_> = layout
        .source_map
        .warnings
        .iter()
        .map(|warning| {
            let (uri, diagnostic) =
                execution_diagnostic(root, &layout.source_map, warning, true, false);
            json!({"uri": uri, "diagnostic": diagnostic})
        })
        .collect();
    let canonical = fs::canonicalize(output).unwrap_or_else(|_| output.clone());
    let sources: Vec<_> = layout
        .source_map
        .sources
        .iter()
        .enumerate()
        .map(|(index, file)| {
            json!({"path": file.path, "uri": if file.path.starts_with("latech:") {
                file.path.clone()
            } else {
                output_uri(Path::new(&file.path))
            }, "role": if layout.source_map.stream_sources.contains(&index) { "stream" }
                else if layout.source_map.generated_sources.contains(&index) { "generated" }
                else { "executed" }, "managed": layout.source_map.managed_sources.contains(&index)})
        })
        .collect();
    let binary_sources: Vec<_> = layout
        .source_map
        .binary_sources
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let location = execution_location(root, &layout.source_map, file.loaded_from.span);
            json!({"path": file.path, "uri": output_uri(Path::new(&file.path)),
            "byteLength": file.byte_len, "loadedFrom": location,
            "expansion": file.loaded_from.expansion,
            "metadataOnly": layout.source_map.metadata_sources.contains(&index),
            "managed": layout.source_map.managed_metadata_sources.contains(&index)})
        })
        .collect();
    let generated_files: Vec<_> = layout
        .source_map
        .generated_files
        .iter()
        .map(|file| {
            json!({"path": file.path, "uri": output_uri(Path::new(&file.path)), "text": file.text,
            "origin": execution_location(root, &layout.source_map, file.origin.span),
            "expansion": file.origin.expansion})
        })
        .collect();
    Ok(
        json!({"uri": output_uri(&canonical), "sourceUri": source_uri, "sourceVersion": snapshot.version,
        "pages": layout.pages.len(), "bytes": pdf.len(), "warnings": warnings,
        "mainSource": layout.source_map.main_source,
        "binaryMain": layout.source_map.binary_main,
        "sources": sources, "binarySources": binary_sources, "generatedFiles": generated_files}),
    )
}
