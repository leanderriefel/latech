//! Admission policy for the native bounded transport. Serialization and waits
//! happen outside application locks; generation checks and admission are atomic.
use super::{VersionMap, VersionState};
use latech_lsp_wire::{
    AdmissionError, AdmissionKind, EncodeError, ErrorCode, Message, Outbound, PreparedFrame,
    RequestId, Response, WaitStatus,
};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Output {
    outbound: Outbound,
    aborted: Arc<AtomicBool>,
}

impl Output {
    pub(super) fn new(outbound: Outbound) -> Self {
        Self {
            outbound,
            aborted: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn abort(&self) {
        self.aborted.store(true, Ordering::Release);
    }

    fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::Acquire)
    }

    fn wait(&self, bytes: usize) -> io::Result<()> {
        if self.is_aborted() {
            return Err(io::Error::other("LSP output admission stopped"));
        }
        match self
            .outbound
            .wait_for_space(bytes, Duration::from_millis(50))
        {
            WaitStatus::Ready | WaitStatus::TimedOut => Ok(()),
            status => Err(io::Error::other(format!(
                "LSP output unavailable: {status:?}"
            ))),
        }
    }

    pub(super) fn publish_if(
        &self,
        message: Message,
        attempt: impl FnMut(&Outbound, PreparedFrame) -> Option<Result<(), AdmissionError>>,
    ) -> io::Result<bool> {
        let frame = match message {
            Message::Response(response) => self.prepare_response(response)?,
            other => self.outbound.prepare(other).map_err(io::Error::other)?,
        };
        self.publish_frame_if(frame, attempt)
    }

    pub(super) fn publish_frame_if(
        &self,
        mut frame: PreparedFrame,
        mut attempt: impl FnMut(&Outbound, PreparedFrame) -> Option<Result<(), AdmissionError>>,
    ) -> io::Result<bool> {
        loop {
            if self.is_aborted() {
                return Err(io::Error::other("LSP output admission stopped"));
            }
            let Some(admission) = attempt(&self.outbound, frame) else {
                return Ok(false);
            };
            match admission {
                Ok(()) => return Ok(true),
                Err(error) if error.kind == AdmissionKind::Full => {
                    frame = error.frame;
                    self.wait(frame.len())?;
                }
                Err(error) => {
                    return Err(io::Error::other(format!(
                        "LSP output unavailable: {:?}",
                        error.kind
                    )));
                }
            }
        }
    }

    pub(super) fn send(&self, message: Message) -> io::Result<()> {
        self.publish_if(message, |outbound, frame| Some(outbound.try_send(frame)))?;
        Ok(())
    }

    pub(super) fn respond(&self, response: Response) -> io::Result<()> {
        self.send(Message::Response(response))
    }

    /// Oversized result bodies receive a bounded error response. In particular,
    /// a command result failing serialization does not undo published files.
    pub(super) fn prepare_response(&self, response: Response) -> io::Result<PreparedFrame> {
        let id = response.id.clone();
        self.outbound
            .prepare(Message::Response(response))
            .or_else(|error| self.output_error(id, error))
    }

    pub(super) fn max_nodes(&self) -> usize {
        self.outbound.output_limit().max_nodes
    }

    pub(super) fn send_frame(&self, frame: PreparedFrame) -> io::Result<()> {
        self.publish_frame_if(frame, |outbound, frame| Some(outbound.try_send(frame)))?;
        Ok(())
    }

    pub(super) fn notify(&self, method: &str, params: latech_json::View<'_>) -> io::Result<()> {
        let frame = self
            .outbound
            .prepare_notification(method, params)
            .map_err(io::Error::other)?;
        self.send_frame(frame)
    }

    pub(super) fn prepare_result(
        &self,
        id: &RequestId,
        result: latech_json::View<'_>,
    ) -> io::Result<PreparedFrame> {
        self.outbound
            .prepare_result(id, result)
            .or_else(|error| self.output_error(Some(id.clone()), error))
    }

    fn output_error(&self, id: Option<RequestId>, error: EncodeError) -> io::Result<PreparedFrame> {
        self.outbound
            .prepare(Message::Response(Response::error(
                id,
                ErrorCode::RequestFailed as i32,
                format!("LSP response exceeds output limits: {error}"),
            )))
            .map_err(io::Error::other)
    }

    pub(super) fn publish_current(
        &self,
        message: Message,
        versions: &VersionMap,
        uri: &str,
        generation: u64,
    ) -> io::Result<bool> {
        self.publish_if(message, |outbound, frame| {
            let current: std::sync::MutexGuard<'_, VersionState> =
                versions.lock().expect("version state lock");
            if current.latest.get(uri) != Some(&generation) {
                return None;
            }
            Some(outbound.try_send(frame))
        })
    }
}
