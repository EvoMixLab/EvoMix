//! Claude Code as an ACP backend: the person's own `claude` runs unmodified on a terminal.
//!
//! The driver starts `claude` through the supervised process path, passes the session's hook
//! settings file, and is ready once Claude Code reports its start and that it can take a message.

mod command;
mod launch;
mod ready;
mod runtime;
mod session;
// The pairing and the turn's end are wired into the session two slices up.
#[allow(dead_code)]
mod messages;
mod status;
// The transcript follower is wired into the session in the next slice of this stack.
#[allow(dead_code)]
mod tail;
#[allow(dead_code)]
mod turn;
#[allow(dead_code)]
mod turn_end;
// The text of a message is wired into the session in the next slice of this stack.
#[allow(dead_code)]
mod text;

use std::time::Duration;

use crate::Environment;
use crate::acp::driver::{
    BoxFuture, Driver, DriverError, DriverErrorKind, DriverSession, LoadedSession, SessionSpec,
};

/// How long Claude Code has to report that it started and that it can take a message.
pub const READY_TIMEOUT: Duration = Duration::from_secs(10);

/// The Claude Code driver: it runs `claude` from the person's own installation.
pub struct ClaudeCode {
    environment: Environment,
    ready_timeout: Duration,
}

impl ClaudeCode {
    pub fn new(environment: Environment) -> Self {
        Self::with_ready_timeout(environment, READY_TIMEOUT)
    }

    /// A driver that gives up on readiness after `ready_timeout`.
    pub fn with_ready_timeout(environment: Environment, ready_timeout: Duration) -> Self {
        Self {
            environment,
            ready_timeout,
        }
    }
}

/// A failure with a label the ACP error carries as `data.kind`.
pub(crate) fn failure(label: &str, message: String) -> DriverError {
    DriverError {
        kind: DriverErrorKind::General,
        message,
        detail: String::new(),
        hook_kind: Some(label.to_owned()),
    }
}

impl Driver for ClaudeCode {
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        Box::pin(async move {
            let session = session::start(&self.environment, spec, self.ready_timeout).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }

    fn load_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        Box::pin(async {
            Err(DriverError::general(
                "Loading a Claude Code session is not available yet",
            ))
        })
    }

    fn resume_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        Box::pin(async {
            Err(DriverError::general(
                "Resuming a Claude Code session is not available yet",
            ))
        })
    }
}
