//! Claude Code as an ACP backend: the person's own `claude` runs unmodified on a terminal.
//!
//! The driver starts `claude` through the supervised process path, passes the session's hook
//! settings file, and is ready once Claude Code reports its start and leaves line mode.

mod command;
mod history;
mod hooks;
mod launch;
mod messages;
mod ready;
mod runtime;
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

use std::time::Duration;

use crate::Environment;
use crate::acp::driver::{
    BoxFuture, Driver, DriverError, DriverErrorKind, DriverSession, LoadedSession, SessionSpec,
};

/// How long Claude Code has to report that it started and to leave line mode.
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

    fn load_session(&self, spec: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        Box::pin(async move {
            let (session, history) =
                session::load(&self.environment, spec, self.ready_timeout).await?;
            Ok(LoadedSession {
                session: Box::new(session) as Box<dyn DriverSession>,
                history,
            })
        })
    }

    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        Box::pin(async move {
            let session = session::resume(&self.environment, spec, self.ready_timeout).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}
