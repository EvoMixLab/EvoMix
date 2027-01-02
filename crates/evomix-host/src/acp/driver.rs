//! Backend session runtime abstraction behind the ACP v1 server.
//!
//! The ACP server in `src/acp/` talks only to [`Driver`] and [`DriverSession`]. The PTY runtime and
//! the in-memory test driver implement them. The startup, streaming and cancel rules that
//! implementations must follow are part of the feature specification in issue #11.
//!
//! The protocol layer relies on these obligations:
//!
//! - `load_session` returns prior history in [`LoadedSession::history`]. The protocol layer replays
//!   it, so the driver must not also send it through `spec.updates`.
//! - A `prompt` future may be dropped at any time, for example on cancel fallback or client
//!   disconnect. Dropping it must neither leak the runtime nor stop hook consumption.
//! - `close` is idempotent, and a session dropped without `close` must end its runtime in `Drop`.
//! - Startup futures are dropped when the readiness timeout fires, so every task or child process
//!   they start must be owned by a guard that is dropped with the future.
//! - Streamed text is reconciled with the transcript when a turn ends. `Stop.last_assistant_message`
//!   covers only the last text segment, so it must never replace a whole turn.
//! - Errors never carry hook URLs or other tokens.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use agent_client_protocol::v1::schema::{
    ContentBlock, McpServerStdio, Meta, SessionId, SessionUpdate,
};
use tokio::sync::oneshot;

use crate::acp::agent_end::AgentEnd;
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
pub use crate::acp::permission_flow::terminal::{
    TerminalAnswer, TerminalQuestion, TerminalQuestions,
};
use crate::acp::tools::ToolHandle;
pub use crate::acp::turn::TurnOutcome;

/// Boxed `Send` future used by the object-safe driver traits without extra crates.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Error category driving the JSON-RPC error code on `session/prompt` or session setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverErrorKind {
    General,
    RateLimit,
    Authentication,
    SessionNotFound,
    Cancelled,
    InvalidParams,
}

/// An actionable backend error. Never carries secrets or tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError {
    pub kind: DriverErrorKind,
    pub message: String,
    pub detail: String,
    pub hook_kind: Option<String>,
    /// The turn that this error ends; it never reaches the client.
    prompt_id: Option<String>,
}

impl DriverError {
    /// Builds an error from its parts; `label` is the `error.data.kind` that the client sees.
    pub fn new(
        kind: DriverErrorKind,
        message: impl Into<String>,
        detail: impl Into<String>,
        label: Option<String>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: detail.into(),
            hook_kind: label,
            prompt_id: None,
        }
    }

    pub fn general(message: impl Into<String>) -> Self {
        Self::new(DriverErrorKind::General, message, String::new(), None)
    }

    pub fn rate_limit(detail: impl Into<String>) -> Self {
        Self::new(
            DriverErrorKind::RateLimit,
            "Model API error: rate_limit",
            detail,
            Some("rate_limit".into()),
        )
    }

    pub fn auth_required(detail: impl Into<String>) -> Self {
        Self::new(
            DriverErrorKind::Authentication,
            "Authentication required",
            detail,
            Some("authentication_failed".into()),
        )
    }

    pub fn session_not_found(detail: impl Into<String>) -> Self {
        Self::new(
            DriverErrorKind::SessionNotFound,
            "Session not found",
            detail,
            None,
        )
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new(DriverErrorKind::Cancelled, message, String::new(), None)
    }

    /// Refuses a request whose parameters the driver does not support; the client gets JSON-RPC -32602.
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(DriverErrorKind::InvalidParams, message, String::new(), None)
    }

    /// Names the turn that this error ends, so only the open calls of that turn are closed with it.
    pub fn with_prompt_id(mut self, prompt_id: impl Into<String>) -> Self {
        self.prompt_id = Some(prompt_id.into());
        self
    }

    pub(crate) fn prompt_id(&self) -> Option<&str> {
        self.prompt_id.as_deref()
    }

    /// Builds the error for a `StopFailure` `error` field value from Claude Code hooks.
    pub fn model_error(hook_kind: &str, detail: &str) -> Self {
        match hook_kind {
            "rate_limit" => Self::rate_limit(detail.to_owned()),
            "authentication_failed" => Self::auth_required(detail.to_owned()),
            other => Self::new(
                DriverErrorKind::General,
                format!("Model API error: {other}"),
                detail.to_owned(),
                Some(other.to_owned()),
            ),
        }
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for DriverError {}

/// Parameters shared by session creation, load and resume for one session.
#[derive(Debug)]
pub struct SessionSpec {
    /// The client-visible id; the backend conversation uses the same id.
    pub session_id: SessionId,
    pub cwd: PathBuf,
    /// From `_meta["evomix/model"]`.
    pub model: Option<String>,
    /// From `_meta["evomix/permissionMode"]`; `None` when the client chose no mode, and then the driver passes no mode flag.
    pub permission_mode: Option<String>,
    /// Stdio servers only.
    pub mcp_servers: Vec<McpServerStdio>,
    /// Existing `0600` hook settings file to pass to the backend.
    pub settings_path: PathBuf,
    /// Ordered `session/update` sender for this session. Nothing sent during `create_session` is written before
    /// its answer, so a `flush`, or a send that waits for room, awaited there waits for that answer, which waits
    /// for `create_session`.
    pub updates: UpdateSender,
    /// Tool-call coordination; JSONL tool uses and results are bound through it.
    pub tools: ToolHandle,
    /// Non-permission hook events. Permission requests never reach the driver.
    pub hook_events: HookEventStream,
    /// Asks the client about questions that stand only in the terminal.
    pub terminal_questions: TerminalQuestions,
    /// Tells the server that Claude Code has ended; see [`AgentEnd::ended`].
    pub agent_end: AgentEnd,
    /// Held by the driver for as long as the program of this start runs. A start that the server stops keeps its
    /// session id held until this sender is dropped, so a driver must drop it once its program has ended.
    pub program_end: oneshot::Sender<()>,
}

/// A session that the driver has created or resumed, with what its response says about it.
pub struct CreatedSession {
    pub session: Box<dyn DriverSession>,
    /// Put unchanged into `_meta` of the `session/new` or `session/resume` response; `None` adds no `_meta`.
    pub meta: Option<Meta>,
}

/// A loaded session together with its history to replay before the `session/load` response.
pub struct LoadedSession {
    pub session: Box<dyn DriverSession>,
    pub history: Vec<SessionUpdate>,
    /// Put unchanged into `_meta` of the `session/load` response; `None` adds no `_meta`.
    pub meta: Option<Meta>,
}

/// Factory creating or restoring backend sessions for one ACP connection.
pub trait Driver: Send + Sync + 'static {
    /// Starts a new conversation under `spec.session_id`; resolves once it can take prompts.
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>>;

    /// Reattaches to an existing conversation and returns its history for replay.
    fn load_session(&self, spec: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>>;

    /// Reattaches to an existing conversation without replaying its history.
    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>>;
}

/// One live backend session. Implementations use interior mutability, never locking across turns.
pub trait DriverSession: Send + Sync + 'static {
    /// Runs one turn; every update goes through the spec's `updates` sender before this resolves.
    fn prompt(&self, prompt: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>>;

    /// Asks the running turn to stop, or the work that Claude Code started itself when no prompt
    /// runs. Called at most once per cancelled turn and once per run of such work, never while idle.
    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>>;

    /// Ends the runtime. Idempotent.
    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>;
}

impl fmt::Debug for LoadedSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoadedSession")
            .field("history_len", &self.history.len())
            .finish()
    }
}
