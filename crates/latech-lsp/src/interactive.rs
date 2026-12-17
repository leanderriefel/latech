use super::*;
use latech_lsp_wire::{PreparedFrame, RequestId};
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

    fn run(
        &self,
        cache: &mut semantic_tokens::Cache,
        output: &Output,
    ) -> std::io::Result<PreparedFrame> {
        let Some(document) = self.revision.upgrade() else {
            return output.prepare_response(self.modified());
        };
        // Only the live document and this worker own a revision. Queued jobs
        // must never pin a succession of large, superseded syntax trees.
        let stale = || Arc::strong_count(&document) == 1;
        let cancelled = || self.cancelled.load(Ordering::Relaxed) || stale();
        let prepare = |view: View<'_>| output.prepare_result(&self.id, view);
        let frame = match &self.query {
            Query::Symbols => Ok(document_symbols(
                &document,
                &cancelled,
                output.max_nodes(),
                prepare,
            )),
            Query::Selection(positions) => selection_ranges(&document, positions, &cancelled)
                .map(|value| prepare(View::Value(&value)))
                .ok_or((ErrorCode::InvalidParams, "invalid request parameters")),
            Query::Folding => Ok(prepare(View::Value(&folding_ranges(&document, &cancelled)))),
            Query::Tokens(previous) => cache
                .result(&document, previous.as_deref(), &cancelled, prepare)
                .map_err(|message| (ErrorCode::RequestFailed, message)),
        };
        match frame {
            _ if stale() => output.prepare_response(self.modified()),
            Ok(frame) => frame,
            Err((code, message)) => output.prepare_response(Response::new_err(
                self.id.clone(),
                code as i32,
                message.into(),
            )),
        }
    }

    fn publish(
        self: &Arc<Self>,
        output: &Output,
        active: &Pending,
        frame: PreparedFrame,
    ) -> std::io::Result<()> {
        let publish = |frame, check_revision: bool| {
            output.publish_frame_if(frame, |outbound, frame| {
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
        if !publish(frame, true)? && !self.cancelled.load(Ordering::Relaxed) {
            publish(output.prepare_response(self.modified())?, false)?;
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
    pub(super) fn new(output: Output) -> Self {
        let (wake, receiver) = mpsc::sync_channel(1);
        let pending = Pending::default();
        let active = Arc::clone(&pending);
        let thread = thread::spawn(move || {
            let mut cache = semantic_tokens::Cache::new(output.max_nodes());
            loop {
                let current = active.lock().expect("document queries").front().cloned();
                let Some(job) = current else {
                    if receiver.recv().is_err() {
                        return;
                    }
                    continue;
                };
                let frame = job.run(&mut cache, &output);
                if job.cancelled.load(Ordering::Relaxed) {
                    continue;
                }
                if frame
                    .and_then(|frame| job.publish(&output, &active, frame))
                    .is_err()
                {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Write};

    struct Capture(Vec<u8>, mpsc::Sender<Vec<u8>>);

    impl Write for Capture {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.1.send(std::mem::take(&mut self.0)).unwrap();
            Ok(())
        }
    }

    #[test]
    fn prepared_tokens_recheck_cancellation_and_revision_at_admission() {
        let (send, receive) = mpsc::channel();
        let (connection, _threads) = Connection::start(
            io::empty(),
            Capture(vec![], send),
            TransportOptions::default(),
        )
        .unwrap();
        let output = Output::new(connection.outgoing);
        let mut cache = semantic_tokens::Cache::new(output.max_nodes());
        let doc = Document::new("😀\\a\r\n\\b".into(), 1);
        let active = Pending::default();
        let job = |id| {
            let job = Arc::new(Job {
                id,
                revision: Arc::downgrade(doc.revision.as_ref().unwrap()),
                query: Query::Tokens(None),
                cancelled: AtomicBool::new(false),
            });
            active.lock().unwrap().push_back(Arc::clone(&job));
            job
        };
        let cancelled = job(1.into());
        let frame = cancelled.run(&mut cache, &output).unwrap();
        active.lock().unwrap().pop_front();
        cancelled.cancelled.store(true, Ordering::Relaxed);
        cancelled.publish(&output, &active, frame).unwrap();

        let current = job(RequestId::String("😀\"\n".into()));
        let frame = current.run(&mut cache, &output).unwrap();
        current.publish(&output, &active, frame).unwrap();
        let stale = job((-1).into());
        let frame = stale.run(&mut cache, &output).unwrap();
        drop(doc);
        stale.publish(&output, &active, frame).unwrap();

        for body in [
            r#"{"id":"😀\"\n","jsonrpc":"2.0","result":{"data":[0,2,2,0,0,1,0,2,0,0],"resultId":"0"}}"#,
            r#"{"error":{"code":-32801,"message":"Document changed"},"id":-1,"jsonrpc":"2.0"}"#,
        ] {
            let frame = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                frame,
                format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()
            );
        }
    }
}
