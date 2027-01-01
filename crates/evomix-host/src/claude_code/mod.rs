//! Claude Code as an ACP backend: the person's own `claude` runs unmodified on a terminal.
//!
//! The driver starts `claude` through the supervised process path, passes the session's hook
//! settings file, and is ready once Claude Code reports its start and leaves line mode.

mod cancel;
mod command;
mod history;
mod hooks;
#[cfg_attr(not(test), expect(dead_code, reason = "messages do not use it yet"))]
mod input_line;
mod launch;
mod mcp;
mod messages;
mod ready;
mod runtime;
mod send;
mod session;
mod starting;
mod state;
mod status;
mod tail;
mod text;
mod transcript;
mod turn;
mod turn_end;
mod writer;

use std::path::PathBuf;
use std::time::Duration;

pub(crate) use self::text::is_ignorable;
use crate::acp::driver::{
    BoxFuture, CreatedSession, Driver, DriverError, DriverErrorKind, LoadedSession, SessionSpec,
};
use crate::claude_code::cancel::FALLBACK;
use crate::claude_code::turn::Fault;
use crate::{Environment, Program, Version};

/// How long Claude Code has to report that it started and to leave line mode.
pub const READY_TIMEOUT: Duration = Duration::from_secs(10);

/// How long Claude Code has to accept a message; after that it is ended and the prompt fails.
pub const ACCEPT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long Claude Code has after the terminal reports `state=working` for a message until its
/// `UserPromptSubmit` hook must have come.
pub const HOOKS_TIMEOUT: Duration = Duration::from_secs(10);

/// The Claude Code driver: it runs `claude` from the person's own installation.
pub struct ClaudeCode {
    environment: Environment,
    /// The program the caller found; `None` lets the driver look for `claude` itself.
    program: Option<Program>,
    ready_timeout: Duration,
    accept_timeout: Duration,
    hooks_timeout: Duration,
    cancel_fallback: Duration,
}

impl ClaudeCode {
    pub fn new(environment: Environment) -> Self {
        Self::with_ready_timeout(environment, READY_TIMEOUT)
    }

    /// A driver that starts the program the caller found at `path`, of `version`, instead of
    /// looking for `claude` and running `claude --version` again. The caller must have found the
    /// program right before the start: Claude Code updates itself, so the version asked for
    /// earlier can be stale by the time the program runs.
    pub fn with_program(path: PathBuf, version: Version, environment: Environment) -> Self {
        Self {
            program: Some(Program::found(path, version, environment.clone())),
            ..Self::with_ready_timeout(environment, READY_TIMEOUT)
        }
    }

    /// A driver that gives up on readiness after `ready_timeout`.
    pub fn with_ready_timeout(environment: Environment, ready_timeout: Duration) -> Self {
        Self {
            environment,
            program: None,
            ready_timeout,
            accept_timeout: ACCEPT_TIMEOUT,
            hooks_timeout: HOOKS_TIMEOUT,
            cancel_fallback: FALLBACK,
        }
    }

    /// A driver that ends Claude Code when it has not accepted a message after `accept_timeout`.
    pub fn with_accept_timeout(mut self, accept_timeout: Duration) -> Self {
        self.accept_timeout = accept_timeout;
        self
    }

    /// A driver that fails a message with `hooks_unreachable` when Claude Code reported
    /// `state=working` and its `UserPromptSubmit` hook has not come after `hooks_timeout`.
    pub fn with_hooks_timeout(mut self, hooks_timeout: Duration) -> Self {
        self.hooks_timeout = hooks_timeout;
        self
    }

    /// A driver that ends Claude Code when a cancelled turn has not stopped within `cancel_fallback`.
    pub fn with_cancel_fallback(mut self, cancel_fallback: Duration) -> Self {
        self.cancel_fallback = cancel_fallback;
        self
    }
}

/// A failure with a label the ACP error carries as `data.kind`.
pub(crate) fn failure(label: &str, message: String) -> DriverError {
    DriverError::new(
        DriverErrorKind::General,
        message,
        String::new(),
        Some(label.to_owned()),
    )
}

/// A failure whose `detail` says only what happened, while `message` also tells the person what
/// to do: the app writes its own advice from the kind, so `detail` must not repeat it.
pub(crate) fn failure_advice(label: &str, detail: String, advice: &str) -> DriverError {
    let message = format!("{detail} {advice}");
    DriverError::new(
        DriverErrorKind::General,
        message,
        detail,
        Some(label.to_owned()),
    )
}

/// The error a prompt gets for a fault of the session, such as a lost hook event.
pub(crate) fn fault_failure(fault: &Fault) -> DriverError {
    DriverError::new(
        DriverErrorKind::General,
        fault.message.clone(),
        fault.detail.clone(),
        Some(fault.kind.clone()),
    )
}

fn created(session: session::ClaudeSession) -> CreatedSession {
    CreatedSession {
        session: Box::new(session),
        meta: None,
    }
}

impl Driver for ClaudeCode {
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        Box::pin(async move {
            let session = session::start(self, spec).await?;
            Ok(created(session))
        })
    }

    fn load_session(&self, spec: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        Box::pin(async move {
            let (session, history) = session::load(self, spec).await?;
            Ok(LoadedSession {
                session: Box::new(session),
                history,
                meta: None,
            })
        })
    }

    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        Box::pin(async move {
            let session = session::resume(self, spec).await?;
            Ok(created(session))
        })
    }
}
