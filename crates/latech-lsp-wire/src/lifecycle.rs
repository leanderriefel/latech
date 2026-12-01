use crate::{ErrorCode, Message, Response};
use latech_json::Value;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase {
    #[default]
    BeforeInitialize,
    Initializing,
    AwaitInitialized,
    Running,
    ShuttingDown,
    AwaitExit,
    Exited,
}

/// Created only by an orderly lifecycle exit action. The caller must use the
/// lifecycle associated with this IO connection; this is not an IO identity.
#[derive(Debug)]
pub struct NormalExit {
    _private: (),
}

#[derive(Debug)]
pub enum LifecycleAction {
    Initialize,
    Dispatch,
    Ignore,
    Reply(Response),
    /// Stop/cancel application workers, enqueue the null result, then call
    /// shutdown_response_sent. The helper does not run application cleanup.
    Shutdown,
    Exit {
        code: i32,
        normal: Option<NormalExit>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleError {
    WrongPhase,
    UnexpectedEof,
    EarlyExit,
}
impl fmt::Display for LifecycleError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "LSP lifecycle failure: {self:?}")
    }
}
impl std::error::Error for LifecycleError {}

#[derive(Debug, Default)]
pub struct Lifecycle {
    phase: Phase,
    normal: bool,
}

pub(crate) fn is_exit(message: &Message) -> bool {
    matches!(message,Message::Notification(notification) if notification.method=="exit" && notification.params.is_null())
}

impl Lifecycle {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Call after the initialize result has been admitted to the output queue.
    pub fn initialize_response_sent(&mut self) -> Result<(), LifecycleError> {
        if self.phase != Phase::Initializing {
            return Err(LifecycleError::WrongPhase);
        }
        self.phase = Phase::AwaitInitialized;
        Ok(())
    }

    /// Call only after cleanup and admission of the shutdown null response.
    pub fn shutdown_response_sent(&mut self) -> Result<(), LifecycleError> {
        if self.phase != Phase::ShuttingDown {
            return Err(LifecycleError::WrongPhase);
        }
        self.phase = Phase::AwaitExit;
        Ok(())
    }

    pub fn on_message(&mut self, message: &Message) -> LifecycleAction {
        if self.phase == Phase::Exited {
            return LifecycleAction::Ignore;
        }
        if is_exit(message) {
            self.normal = self.phase == Phase::AwaitExit;
            self.phase = Phase::Exited;
            return LifecycleAction::Exit {
                code: if self.normal { 0 } else { 1 },
                normal: self.normal.then_some(NormalExit { _private: () }),
            };
        }
        match message {
            Message::Request(request) => {
                let error = |code: ErrorCode, text: &str| {
                    LifecycleAction::Reply(Response::new_err(
                        request.id.clone(),
                        code as i32,
                        text.into(),
                    ))
                };
                match self.phase {
                    Phase::BeforeInitialize if request.method == "initialize" => {
                        self.phase = Phase::Initializing;
                        LifecycleAction::Initialize
                    }
                    Phase::BeforeInitialize | Phase::Initializing | Phase::AwaitInitialized => {
                        error(
                            ErrorCode::ServerNotInitialized,
                            "server initialization has not completed",
                        )
                    }
                    Phase::ShuttingDown | Phase::AwaitExit => {
                        error(ErrorCode::InvalidRequest, "server has shut down; send exit")
                    }
                    Phase::Running if request.method == "initialize" => error(
                        ErrorCode::InvalidRequest,
                        "initialize may only be requested once",
                    ),
                    Phase::Running if request.method == "shutdown" => {
                        if !request.params.is_null() {
                            return error(ErrorCode::InvalidParams, "shutdown has no parameters");
                        }
                        self.phase = Phase::ShuttingDown;
                        LifecycleAction::Shutdown
                    }
                    Phase::Running => LifecycleAction::Dispatch,
                    Phase::Exited => LifecycleAction::Ignore,
                }
            }
            Message::Notification(notification) => {
                if self.phase == Phase::AwaitInitialized && notification.method == "initialized" {
                    self.phase = Phase::Running;
                    LifecycleAction::Ignore
                } else if self.phase == Phase::Running && notification.method != "initialized" {
                    LifecycleAction::Dispatch
                } else {
                    LifecycleAction::Ignore
                }
            }
            // initialize permits window/showMessageRequest, whose client reply
            // may arrive before InitializeResult. Responses are not the extra
            // requests/notifications forbidden during that phase. Correlation
            // and handling unsolicited responses belong to the consumer.
            Message::Response(_) => LifecycleAction::Dispatch,
        }
    }

    /// EOF alone, including after shutdown but before exit, is not normal exit.
    pub fn on_eof(&self) -> Result<(), LifecycleError> {
        if self.normal {
            Ok(())
        } else if self.phase == Phase::Exited {
            Err(LifecycleError::EarlyExit)
        } else {
            Err(LifecycleError::UnexpectedEof)
        }
    }

    pub fn shutdown_result(id: crate::RequestId) -> Response {
        Response::new_ok(id, Value::Null)
    }
}
