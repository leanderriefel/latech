use super::*;
use latech_lsp_wire::RequestId;
use std::{
    collections::VecDeque,
    sync::{
        Weak,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_PENDING: usize = 8;

pub(super) enum Query {
    Symbols,
    Selection(Vec<Position>),
    Folding,
    Tokens(Option<String>),
}

impl Query {
    pub(super) fn decode(request: &Request) -> Option<Result<Self, &'static str>> {
        Some(match request.method.as_str() {
            "textDocument/documentSymbol" => Ok(Self::Symbols),
            "textDocument/selectionRange" => request
                .params
                .get("positions")
                .and_then(Value::as_array)
                .and_then(|positions| positions.iter().map(Position::decode).collect())
                .map(Self::Selection)
                .ok_or("invalid request parameters"),
            "textDocument/foldingRange" => Ok(Self::Folding),
            "textDocument/semanticTokens/full" => Ok(Self::Tokens(None)),
            semantic_tokens::DELTA_METHOD => request
                .params
                .get("previousResultId")
                .and_then(Value::as_str)
                // Longer IDs cannot match a decimal u64 in the cache.
                .map(|id| Self::Tokens((id.len() <= 20).then(|| id.to_owned())))
                .ok_or("missing or invalid previousResultId"),
            _ => return None,
        })
    }
}

struct Job {
    id: RequestId,
    revision: Weak<Revision>,
    query: Query,
    cancelled: AtomicBool,
}

impl Job {
    fn modified(&self) -> Response {
        Response::new_err(
            self.id.clone(),
            ErrorCode::ContentModified as i32,
            "Document changed".into(),
        )
    }

    fn run(&self, cache: &mut semantic_tokens::Cache) -> Response {
        let Some(document) = self.revision.upgrade() else {
            return self.modified();
        };
        // Only the live document and this worker own a revision. Queued jobs
        // must never pin a succession of large, superseded syntax trees.
        let stale = || Arc::strong_count(&document) == 1;
        let cancelled = || self.cancelled.load(Ordering::Relaxed) || stale();
        let value = match &self.query {
            Query::Symbols => Ok(document_symbols(&document, &cancelled)),
            Query::Selection(positions) => selection_ranges(&document, positions, &cancelled)
                .ok_or((ErrorCode::InvalidParams, "invalid request parameters")),
            Query::Folding => Ok(folding_ranges(&document, &cancelled)),
            Query::Tokens(previous) => cache
                .result(&document, previous.as_deref(), &cancelled)
                .map_err(|message| (ErrorCode::RequestFailed, message)),
        };
        match value {
            _ if stale() => self.modified(),
            Ok(value) => Response::new_ok(self.id.clone(), value),
            Err((code, message)) => Response::new_err(self.id.clone(), code as i32, message.into()),
        }
    }

    fn publish(
        self: &Arc<Self>,
        output: &Output,
        active: &Pending,
        response: Response,
    ) -> std::io::Result<()> {
        let publish = |response, check_revision: bool| {
            output.publish_if(Message::Response(response), |outbound, frame| {
                // Invalidation and admission cannot cross. Drop both locks before
                // waiting for space, then validate the revision again on retry.
                let revision = self.revision.upgrade();
                let current = revision
                    .as_ref()
                    .map(|r| r.current.lock().expect("document revision"));
                let mut queue = active.lock().expect("document queries");
                if !Arc::ptr_eq(queue.front()?, self)
                    || (check_revision && current.as_deref() != Some(&true))
                {
                    return None;
                }
                let admission = outbound.try_send(frame);
                if admission.is_ok() {
                    queue.pop_front();
                }
                Some(admission)
            })
        };
        if !publish(response, true)? && !self.cancelled.load(Ordering::Relaxed) {
            publish(self.modified(), false)?;
        }
        Ok(())
    }
}

type Pending = Arc<Mutex<VecDeque<Arc<Job>>>>;

pub(super) struct Worker {
    pending: Pending,
    wake: mpsc::SyncSender<()>,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    pub(super) fn new(output: Output, max_nodes: usize) -> Self {
        let (wake, receiver) = mpsc::sync_channel(1);
        let pending = Pending::default();
        let active = Arc::clone(&pending);
        let thread = thread::spawn(move || {
            let mut cache = semantic_tokens::Cache::new(max_nodes);
            loop {
                let current = active.lock().expect("document queries").front().cloned();
                let Some(job) = current else {
                    if receiver.recv().is_err() {
                        return;
                    }
                    continue;
                };
                let response = job.run(&mut cache);
                if job.cancelled.load(Ordering::Relaxed) {
                    continue;
                }
                if job.publish(&output, &active, response).is_err() {
                    return;
                }
            }
        });
        Self {
            pending,
            wake,
            thread,
        }
    }

    pub(super) fn submit(
        &self,
        documents: &HashMap<String, Document>,
        project: &mut Project,
        request: Request,
        query: Result<Query, &'static str>,
    ) -> Result<(), Response> {
        let fail = |code: ErrorCode, message: &str| {
            Response::new_err(request.id.clone(), code as i32, message.into())
        };
        let uri = uri_param(&request.params)
            .ok_or_else(|| fail(ErrorCode::InvalidParams, "missing textDocument.uri"))?;
        let query = query.map_err(|message| fail(ErrorCode::InvalidParams, message))?;
        let document = documents
            .get(uri)
            .filter(|doc| !doc.is_bibliography())
            .or_else(|| {
                project.refresh(documents);
                project.document(documents, uri)
            });
        let Some(document) = document else {
            return Err(Response::new_ok(request.id, Value::Null));
        };
        let mut queue = self.pending.lock().expect("document queries");
        if queue.iter().any(|entry| entry.id == request.id) {
            return Err(fail(
                ErrorCode::InvalidRequest,
                "Document request ID already in use",
            ));
        }
        if queue.len() == MAX_PENDING {
            return Err(fail(
                ErrorCode::RequestFailed,
                "Document query queue is full",
            ));
        }
        if let Err(mpsc::TrySendError::Disconnected(())) = self.wake.try_send(()) {
            return Err(fail(
                ErrorCode::RequestFailed,
                "Document query worker unavailable",
            ));
        }
        queue.push_back(Arc::new(Job {
            id: request.id,
            query,
            revision: Arc::downgrade(document.revision.as_ref().expect("document revision")),
            cancelled: AtomicBool::new(false),
        }));
        Ok(())
    }

    pub(super) fn cancel(&self, params: &Value) -> Option<Response> {
        let id = params.get("id").and_then(RequestId::from_value)?;
        self.cancel_matching(|candidate| candidate == &id).pop()
    }

    pub(super) fn cancel_all(&self) -> Vec<Response> {
        self.cancel_matching(|_| true)
    }

    fn cancel_matching(&self, matches: impl Fn(&RequestId) -> bool) -> Vec<Response> {
        let mut responses = Vec::new();
        self.pending
            .lock()
            .expect("document queries")
            .retain(|job| {
                if !matches(&job.id) {
                    return true;
                }
                job.cancelled.store(true, Ordering::Relaxed);
                responses.push(Response::new_err(
                    job.id.clone(),
                    ErrorCode::RequestCanceled as i32,
                    "Document request cancelled".into(),
                ));
                false
            });
        responses
    }

    pub(super) fn stop(self) {
        drop(self.cancel_all());
        drop(self.wake);
        let _ = self.thread.join();
    }
}
