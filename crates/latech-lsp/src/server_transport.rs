//! Admission policy for the native bounded transport. Serialization and waits
//! happen outside application locks; generation checks and admission are atomic.
use super::{VersionMap, VersionState};
use latech_lsp_wire::{
    AdmissionKind, ErrorCode, Message, Outbound, PreparedFrame, Response, WaitStatus,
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

    fn admit(&self, mut frame: PreparedFrame) -> io::Result<()> {
        loop {
            if self.is_aborted() {
                return Err(io::Error::other("LSP output admission stopped"));
            }
            match self.outbound.try_send(frame) {
                Ok(()) => return Ok(()),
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
        let frame = self.outbound.prepare(message).map_err(io::Error::other)?;
        self.admit(frame)
    }

    /// Oversized result bodies receive a bounded error response. In particular,
    /// a command result failing serialization does not undo published files.
    pub(super) fn respond(&self, response: Response) -> io::Result<()> {
        let id = response.id.clone();
        let frame = match self.outbound.prepare(Message::Response(response)) {
            Ok(frame) => frame,
            Err(error) => self
                .outbound
                .prepare(Message::Response(Response::error(
                    id,
                    ErrorCode::RequestFailed as i32,
                    format!("LSP response exceeds output limits: {error}"),
                )))
                .map_err(io::Error::other)?,
        };
        self.admit(frame)
    }

    pub(super) fn publish_current(
        &self,
        message: Message,
        versions: &VersionMap,
        uri: &str,
        generation: u64,
    ) -> io::Result<bool> {
        let mut frame = self.outbound.prepare(message).map_err(io::Error::other)?;
        loop {
            if self.is_aborted() {
                return Err(io::Error::other("LSP output admission stopped"));
            }
            let admission = {
                let current: std::sync::MutexGuard<'_, VersionState> =
                    versions.lock().expect("version state lock");
                if current.latest.get(uri) != Some(&generation) {
                    return Ok(false);
                }
                // No serialization, queue-space wait, IO, or application work
                // occurs while this generation is protected.
                self.outbound.try_send(frame)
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
}
