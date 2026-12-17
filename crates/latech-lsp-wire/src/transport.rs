use crate::{
    DecodeOptions, EncodeError, FrameError, FrameLimits, FrameReader, FrameWriter, Message,
    NormalExit, ProtocolError, RequestId, decode, encode, lifecycle::is_exit,
};
use latech_json::{OutputLimit, View};
use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueLimits {
    pub max_items: usize,
    pub max_bytes: usize,
}
impl Default for QueueLimits {
    fn default() -> Self {
        Self {
            max_items: 8,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransportOptions {
    pub frames: FrameLimits,
    pub decode: DecodeOptions,
    pub output: OutputLimit,
    pub inbound: QueueLimits,
    pub outbound: QueueLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportFailure {
    InvalidLimit,
    AllocationFailed,
    ThreadStart(std::io::ErrorKind),
    InputQuota,
    Output(FrameError),
    ReaderPanicked,
    WriterPanicked,
    Closed,
}
impl fmt::Display for TransportFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "LSP transport failure: {self:?}")
    }
}
impl std::error::Error for TransportFailure {}

struct QueueState<T> {
    items: VecDeque<(T, usize)>,
    bytes: usize,
    closed: bool,
}
struct Queue<T> {
    state: Mutex<QueueState<T>>,
    readable: Condvar,
    writable: Condvar,
    limits: QueueLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueUsage {
    pub items: usize,
    pub bytes: usize,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionKind {
    Full,
    Closed,
    TooLarge,
    IncompatibleLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitStatus {
    Ready,
    TimedOut,
    Closed,
    TooLarge,
}

impl<T> Queue<T> {
    fn new(limits: QueueLimits) -> Result<Self, TransportFailure> {
        if limits.max_items == 0 || limits.max_items > 1024 || limits.max_bytes == 0 {
            return Err(TransportFailure::InvalidLimit);
        }
        let mut items = VecDeque::new();
        items
            .try_reserve_exact(limits.max_items)
            .map_err(|_| TransportFailure::AllocationFailed)?;
        Ok(Self {
            state: Mutex::new(QueueState {
                items,
                bytes: 0,
                closed: false,
            }),
            readable: Condvar::new(),
            writable: Condvar::new(),
            limits,
        })
    }

    fn lock(&self) -> MutexGuard<'_, QueueState<T>> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(error) => {
                let mut guard = error.into_inner();
                guard.closed = true;
                self.readable.notify_all();
                self.writable.notify_all();
                guard
            }
        }
    }

    fn room(&self, state: &QueueState<T>, bytes: usize) -> bool {
        state.items.len() < self.limits.max_items
            && bytes <= self.limits.max_bytes.saturating_sub(state.bytes)
    }

    fn try_push(&self, item: T, bytes: usize) -> Result<(), (AdmissionKind, T)> {
        let mut state = self.lock();
        if state.closed {
            return Err((AdmissionKind::Closed, item));
        }
        if bytes > self.limits.max_bytes {
            return Err((AdmissionKind::TooLarge, item));
        }
        if !self.room(&state, bytes) {
            return Err((AdmissionKind::Full, item));
        }
        state.items.push_back((item, bytes));
        state.bytes += bytes;
        self.readable.notify_one();
        Ok(())
    }

    fn push_wait(&self, item: T, bytes: usize) -> bool {
        let mut state = self.lock();
        if bytes > self.limits.max_bytes {
            return false;
        }
        while !state.closed && !self.room(&state, bytes) {
            state = match self.writable.wait(state) {
                Ok(guard) => guard,
                Err(error) => {
                    let mut guard = error.into_inner();
                    guard.closed = true;
                    guard
                }
            };
        }
        if state.closed {
            return false;
        }
        state.items.push_back((item, bytes));
        state.bytes += bytes;
        self.readable.notify_one();
        true
    }

    fn pop(&self) -> Option<T> {
        let mut state = self.lock();
        loop {
            if let Some((item, bytes)) = state.items.pop_front() {
                state.bytes -= bytes;
                self.writable.notify_all();
                return Some(item);
            }
            if state.closed {
                return None;
            }
            state = match self.readable.wait(state) {
                Ok(guard) => guard,
                Err(error) => {
                    let mut guard = error.into_inner();
                    guard.closed = true;
                    guard
                }
            };
        }
    }

    fn close(&self, discard: bool) {
        let mut state = self.lock();
        state.closed = true;
        if discard {
            state.items.clear();
            state.bytes = 0;
        }
        self.readable.notify_all();
        self.writable.notify_all();
    }

    fn usage(&self) -> QueueUsage {
        let state = self.lock();
        QueueUsage {
            items: state.items.len(),
            bytes: state.bytes,
            closed: state.closed,
        }
    }

    fn wait_space(&self, bytes: usize, timeout: Duration) -> WaitStatus {
        if bytes > self.limits.max_bytes {
            return WaitStatus::TooLarge;
        }
        let start = Instant::now();
        let mut state = self.lock();
        loop {
            if state.closed {
                return WaitStatus::Closed;
            }
            if self.room(&state, bytes) {
                return WaitStatus::Ready;
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return WaitStatus::TimedOut;
            }
            state = match self.writable.wait_timeout(state, remaining) {
                Ok((guard, _)) => guard,
                Err(error) => {
                    let (mut guard, _) = error.into_inner();
                    guard.closed = true;
                    guard
                }
            };
        }
    }
}

/// A validated JSON body. It is move-only so queue refusal retains one owned
/// buffer. No raw-byte constructor can bypass native encoding validation.
pub struct PreparedFrame {
    body: Vec<u8>,
    limit: OutputLimit,
}
impl PreparedFrame {
    pub fn len(&self) -> usize {
        self.body.len()
    }
    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
    }
}
impl fmt::Debug for PreparedFrame {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PreparedFrame")
            .field("bytes", &self.len())
            .finish()
    }
}

pub fn prepare(message: Message, limit: OutputLimit) -> Result<PreparedFrame, EncodeError> {
    encode(message, limit).map(|body| PreparedFrame { body, limit })
}

#[derive(Debug)]
pub struct AdmissionError {
    pub kind: AdmissionKind,
    pub frame: PreparedFrame,
}

struct OutboundLease {
    queue: Arc<Queue<PreparedFrame>>,
}
impl Drop for OutboundLease {
    fn drop(&mut self) {
        self.queue.close(false);
    }
}

#[derive(Clone)]
pub struct Outbound {
    queue: Arc<Queue<PreparedFrame>>,
    _lease: Arc<OutboundLease>,
    output: OutputLimit,
}
impl Outbound {
    /// Prepare outside application locks. The queue byte quota also caps any
    /// body this convenience method will allocate, before serialization output.
    pub fn prepare(&self, message: Message) -> Result<PreparedFrame, EncodeError> {
        prepare(message, self.output_limit())
    }

    /// Validate and frame a borrowed success result under the same queue limits.
    pub fn prepare_result(
        &self,
        id: &RequestId,
        result: View<'_>,
    ) -> Result<PreparedFrame, EncodeError> {
        let limit = self.output_limit();
        let number;
        let id = match id {
            RequestId::Number(n) => {
                number = (*n).into();
                View::Value(&number)
            }
            RequestId::String(s) => View::String(s),
        };
        let body = View::Object(&[
            ("id", id),
            ("jsonrpc", View::String("2.0")),
            ("result", result),
        ])
        .serialize(limit)?;
        Ok(PreparedFrame { body, limit })
    }

    /// Validate and frame borrowed notification parameters under the same limits.
    pub fn prepare_notification(
        &self,
        method: &str,
        params: View<'_>,
    ) -> Result<PreparedFrame, EncodeError> {
        let limit = self.output_limit();
        let body = View::Object(&[
            ("jsonrpc", View::String("2.0")),
            ("method", View::String(method)),
            ("params", params),
        ])
        .serialize(limit)?;
        Ok(PreparedFrame { body, limit })
    }

    pub fn output_limit(&self) -> OutputLimit {
        OutputLimit {
            max_bytes: self.output.max_bytes.min(self.queue.limits.max_bytes),
            ..self.output
        }
    }

    pub fn try_send(&self, frame: PreparedFrame) -> Result<(), AdmissionError> {
        let bytes = frame.len();
        if bytes > self.output.max_bytes {
            return Err(AdmissionError {
                kind: AdmissionKind::TooLarge,
                frame,
            });
        }
        // Prepared bodies are move-only but can originate from the public
        // standalone prepare function. Do not let a weaker encoding policy
        // bypass this connection's node/depth configuration. This conservative
        // check compares the proved limits, rather than reparsing the body.
        if frame.limit.max_depth > self.output.max_depth
            || frame.limit.max_nodes > self.output.max_nodes
        {
            return Err(AdmissionError {
                kind: AdmissionKind::IncompatibleLimits,
                frame,
            });
        }
        self.queue
            .try_push(frame, bytes)
            .map_err(|(kind, frame)| AdmissionError { kind, frame })
    }
    /// This waits only for transport capacity, without reserving it. Release
    /// publication/pending locks before waiting; retry admission afterwards.
    pub fn wait_for_space(&self, bytes: usize, timeout: Duration) -> WaitStatus {
        if bytes > self.output.max_bytes {
            return WaitStatus::TooLarge;
        }
        self.queue.wait_space(bytes, timeout)
    }
    pub fn usage(&self) -> QueueUsage {
        self.queue.usage()
    }
}

#[derive(Debug)]
pub enum Inbound {
    Message(Message),
    Invalid(ProtocolError),
    Eof,
    Framing(FrameError),
}

type Failure = Arc<Mutex<Option<TransportFailure>>>;
fn failure_lock(failure: &Failure) -> MutexGuard<'_, Option<TransportFailure>> {
    failure
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn fail(
    failure: &Failure,
    error: TransportFailure,
    incoming: &Queue<Inbound>,
    outgoing: &Queue<PreparedFrame>,
) {
    let mut state = failure_lock(failure);
    if state.is_none() {
        *state = Some(error);
    }
    drop(state);
    incoming.close(true);
    outgoing.close(true);
}

pub struct Incoming {
    queue: Arc<Queue<Inbound>>,
    failure: Failure,
}
impl Incoming {
    /// Output failure wakes this receiver even when the reader is blocked in
    /// stdin. None means the reader/queue ended; EOF itself is an explicit event.
    pub fn recv(&self) -> Result<Option<Inbound>, TransportFailure> {
        let item = self.queue.pop();
        if let Some(error) = *failure_lock(&self.failure) {
            return Err(error);
        }
        Ok(item)
    }
    pub fn usage(&self) -> QueueUsage {
        self.queue.usage()
    }
}
impl Drop for Incoming {
    fn drop(&mut self) {
        self.queue.close(true);
    }
}

pub struct Connection {
    pub incoming: Incoming,
    pub outgoing: Outbound,
}
pub struct IoThreads {
    reader: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<()>>,
    incoming: Arc<Queue<Inbound>>,
    outgoing: Arc<Queue<PreparedFrame>>,
    failure: Failure,
}

impl IoThreads {
    /// Requires a token from Lifecycle's orderly exit transition. Close further
    /// output admission and drain admitted frames before joining. This does not
    /// promise a timeout/cancellation for a peer-blocked output writer.
    pub fn join_after_exit(mut self, _normal: NormalExit) -> Result<(), TransportFailure> {
        self.outgoing.close(false);
        if let Some(reader) = self.reader.take() {
            reader
                .join()
                .map_err(|_| TransportFailure::ReaderPanicked)?;
        }
        if let Some(writer) = self.writer.take() {
            writer
                .join()
                .map_err(|_| TransportFailure::WriterPanicked)?;
        }
        if let Some(error) = *failure_lock(&self.failure) {
            return Err(error);
        }
        Ok(())
    }
    /// Error-path cleanup. Wakes queue waiters and deliberately detaches IO
    /// handles; standard blocking input/output is not cancelled by this method.
    pub fn detach(self) {
        drop(self);
    }
}
impl Drop for IoThreads {
    fn drop(&mut self) {
        self.incoming.close(true);
        self.outgoing.close(true);
    }
}

impl Connection {
    pub fn stdio(options: TransportOptions) -> Result<(Self, IoThreads), TransportFailure> {
        Self::start(std::io::stdin(), std::io::stdout(), options)
    }

    /// Generic owned IO permits deterministic pipe/half-close/broken-output
    /// verification. There is one reader, one writer, and no dropper thread.
    pub fn start<R: Read + Send + 'static, W: Write + Send + 'static>(
        reader: R,
        writer: W,
        options: TransportOptions,
    ) -> Result<(Self, IoThreads), TransportFailure> {
        let reader =
            FrameReader::new(reader, options.frames).map_err(|_| TransportFailure::InvalidLimit)?;
        if options.decode.json.max_depth > latech_json::MAX_DEPTH
            || options.output.max_depth > latech_json::MAX_DEPTH
        {
            return Err(TransportFailure::InvalidLimit);
        }
        let incoming = Arc::new(Queue::new(options.inbound)?);
        let outgoing = Arc::new(Queue::new(options.outbound)?);
        let failure = Arc::new(Mutex::new(None));
        let ri = Arc::clone(&incoming);
        let ro = Arc::clone(&outgoing);
        let rf = Arc::clone(&failure);
        let reader_thread = thread::Builder::new()
            .name("latech-lsp-reader".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let mut reader = reader;
                    loop {
                        let frame = match reader.read_frame() {
                            Ok(Some(frame)) => frame,
                            Ok(None) => {
                                ri.push_wait(Inbound::Eof, 0);
                                break;
                            }
                            Err(error) => {
                                ri.push_wait(Inbound::Framing(error), 0);
                                break;
                            }
                        };
                        let bytes = frame.len();
                        if bytes > options.inbound.max_bytes {
                            fail(&rf, TransportFailure::InputQuota, &ri, &ro);
                            return;
                        }
                        let decoded = decode(&frame, options.decode);
                        drop(frame);
                        let exit = decoded.as_ref().is_ok_and(is_exit);
                        let event = match decoded {
                            Ok(message) => Inbound::Message(message),
                            Err(error) => Inbound::Invalid(error),
                        };
                        if !ri.push_wait(event, bytes) || exit {
                            break;
                        }
                    }
                    ri.close(false);
                }));
                if result.is_err() {
                    fail(&rf, TransportFailure::ReaderPanicked, &ri, &ro);
                }
            })
            .map_err(|error| TransportFailure::ThreadStart(error.kind()))?;
        let wi = Arc::clone(&incoming);
        let wo = Arc::clone(&outgoing);
        let wf = Arc::clone(&failure);
        let writer_thread = thread::Builder::new()
            .name("latech-lsp-writer".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let mut writer = FrameWriter::new(writer, options.output.max_bytes);
                    while let Some(frame) = wo.pop() {
                        if let Err(error) = writer.write_frame(&frame.body) {
                            fail(&wf, TransportFailure::Output(error), &wi, &wo);
                            return;
                        }
                    }
                }));
                if result.is_err() {
                    fail(&wf, TransportFailure::WriterPanicked, &wi, &wo);
                }
            });
        let writer_thread = match writer_thread {
            Ok(thread) => thread,
            Err(error) => {
                fail(
                    &failure,
                    TransportFailure::ThreadStart(error.kind()),
                    &incoming,
                    &outgoing,
                );
                drop(reader_thread);
                return Err(TransportFailure::ThreadStart(error.kind()));
            }
        };
        let outgoing_handle = Outbound {
            queue: Arc::clone(&outgoing),
            _lease: Arc::new(OutboundLease {
                queue: Arc::clone(&outgoing),
            }),
            output: options.output,
        };
        Ok((
            Self {
                incoming: Incoming {
                    queue: Arc::clone(&incoming),
                    failure: Arc::clone(&failure),
                },
                outgoing: outgoing_handle,
            },
            IoThreads {
                reader: Some(reader_thread),
                writer: Some(writer_thread),
                incoming,
                outgoing,
                failure,
            },
        ))
    }
}
