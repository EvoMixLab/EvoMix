//! Backend session runtime abstraction behind the ACP v1 server.
//!
//! The ACP server in `src/acp/` talks ONLY to [`Driver`] and [`DriverSession`]. The PTY runtime
//! implements these traits; tests implement an in-memory mock.

//! # Factory and startup contract for `Driver`
//!
//! `create_session(spec)` starts a fresh conversation: pass `spec.session_id` (a fresh RFC 4122 v4
//! UUID) to `claude --session-id <uuid>` and always pass `--permission-mode` explicitly (default
//! `spec.permission_mode` is `"manual"`, which hooks report as `"default"`; omitting the flag was
//! measured to start in `auto` mode). Never pass `-p`/`--print` or `--bare`.
//!
//! `load_session(spec)` and `resume_session(spec)` run `--resume <spec.session_id>` (never bare
//! `--resume`, which opens a picker). Claude reuses the same `session_id` and appends to the same
//! `<sid>.jsonl`: start the live JSONL tailer at byte length recorded at spawn (plus `uuid` dedupe)
//! so old lines never re-emit. Both must use `spec.session_id` unchanged (1:1 ACP and Claude id).
//! `load_session` returns prior history in `LoadedSession::history` (do NOT also send it via
//! `spec.updates`); the protocol layer replays and flushes it before the `session/load` response.
//! `resume_session` replays nothing. Missing conversation: return `DriverError::session_not_found`
//! with the CLI's reason (e.g. `No conversation found with session ID: ...`) so protocol answers
//! `-32002` with `error.data.sessionId` and reason in `error.message`.
//!
//! # Session readiness, MCP and trust screens
//!
//! Ready = bridged `SessionStart` hook received on `spec.hook_events` with matching `session_id`
//! and `source` in `{"startup", "resume"}` (never screen `❯` timing). `SessionStart` is configured
//! as one `type: "command"` curl bridge to our loopback HTTP endpoint (HTTP `SessionStart` never
//! fires in interactive PTY); all 10 other hooks are `type: "http"` (`Notification` and
//! `UserPromptSubmit` are not configured). `SessionStart.model` is `None` on resume.
//!
//! Driver's `create_session`/`load_session`/`resume_session` futures resolve only after that
//! `SessionStart` readiness. Before resolving, check that each configured stdio `command` exists as an
//! executable (return `DriverError::general` naming the server if not) and that its MCP child process
//! is still alive at the end of the readiness window. Do not use the first `/v1/messages` `tools`
//! array (MCP tools and `ExitPlanMode` are `ToolSearch`-deferred), do not use `server/discover` as a
//! criterion (`-32601` is normal) and do not probe MCP stdio streams. The protocol layer bounds
//! startup with `session_ready_timeout` (default 10 s), cleans hooks/settings on timeout and drops the
//! future. Every task or child process spawned during startup must be owned by an RAII guard that is
//! dropped with that future, so a timeout never leaks a PTY process group or leaves an orphan task
//! writing to a closed `updates` sender. Errors return `DriverError` without hook URL tokens (the
//! protocol also redacts `/hook/...` URLs in `message`/`detail`).
//!
//! Trust (`❯ No, exit`), theme onboarding and unapproved `ANTHROPIC_API_KEY` prompts emit zero
//! hooks and stay alive on screen: never auto-trust, never press Enter, never fake readiness —
//! return a clear actionable error telling the user to run `claude` once in that directory.

//! # `DriverSession` concurrency, prompt and turn outcomes
//!
//! `DriverSession` is `Send + Sync` with interior mutability. `prompt(blocks)` runs one turn and
//! resolves with `TurnOutcome` or `DriverError`. Use `turn::format_prompt_text` (joins `text`
//! verbatim with newlines, maps `resource_link` `file://` URIs to plain paths without `@`) and write
//! prompt via bracketed paste then `\r` after ~50 ms (never add `!`/`//`/`\\` prefixes). Local TUI
//! slash commands emit no model turn: detect that cleanly in the driver rather than timing out.
//!
//! Send all turn `session/update` values via `spec.updates` before resolving `prompt`; protocol
//! flushes the update queue to a barrier before responding. Map turn-end hooks with
//! `turn::map_turn_end` + `TurnEndSignal::from_hook`: `Stop` -> `end_turn` (including after
//! `interrupt: false` denials or `PostToolUseFailure` — never end `prompt` early on tool denial),
//! `max_output_tokens` -> `max_tokens`, `StopFailure` others -> `DriverError::model_error`,
//! `Interrupt` `permission_denied` (`source: "system"`, `via` absent) -> `refusal`, `Interrupt`
//! `rewind` -> `cancelled` with `_meta["evomix/interrupted"]="rewind"`, other `Interrupt` -> `cancelled`.
//! Ordinary denials continue the turn to `Stop`; `reject-and-stop` stops it via `Interrupt`.
//!
//! # `DriverSession::cancel` and `close`
//!
//! `cancel()` runs concurrently with `prompt()` (never lock a mutex `prompt()` holds across turn
//! end), is called at most once per cancelled turn and never on an idle session. Verified PTY
//! sequence: if the input queue is empty, write one standalone `Esc` immediately (no `Up`). If the
//! queue is non-empty (defensive path), write `Up` as its own write, wait ~150 ms, then write `Esc` as
//! its own write (never merged). Wait for the `Interrupt` hook (~55-77 ms, ~69 ms on 401 backoff).
//! The driver owns a 3 s fallback of its own: if `Interrupt` has not arrived, close the PTY process
//! group and resolve `prompt` as cancelled. About 150 ms after `Interrupt`, write `Ctrl+U` (`\x15`) 12
//! times at 50 ms intervals to clear the draft, then settle for ~100-200 ms. `Ctrl+U` is mandatory on
//! every cancel because a 401 cancel auto-refills the prompt as draft. Never `Ctrl+Y`, never `Esc`
//! when idle, never a blind double `Esc` within ~1.2 s, never `Ctrl+C`, `Ctrl+X Ctrl+S` or
//! `Ctrl+Enter`. Do not override `CLAUDE_CODE_MAX_RETRIES` (Esc cancels backoff in ~69 ms).
//!
//! `prompt` resolves `TurnOutcome::cancelled()` as soon as `Interrupt` (or the driver's fallback) is
//! seen, without waiting for the `Ctrl+U` sequence. The driver guarantees that the next prompt's bytes
//! are queued after that `Ctrl+U` sequence in its serial PTY write queue, so a new turn never races
//! the draft clear. The protocol layer suppresses cancel-caused errors and reports
//! `stopReason: "cancelled"` after the update flush barrier (or after `cancel_fallback` if `prompt`
//! hangs).
//!
//! The `prompt` future may be dropped (cancel fallback or client disconnect). Dropping it must not
//! leak the session process or stop hook consumption: the PTY driver keeps a persistent hook pump task
//! for the session's lifetime. The protocol layer runs `sweep_open`, the 200 ms turn-end grace and the
//! `flush` barrier itself, so the driver must not call `sweep_open` again.
//!
//! `close()` cancels work and ends the whole PTY process group (killing the process group also reaps
//! stdio MCP children); idempotent. Protocol closes hooks/settings and bounds `close()` wait.
//! If the session is dropped without `close()` (for example after the runtime has stopped), its
//! `Drop` must still end the process group.

//! # Fields of `SessionSpec`
//!
//! - `session_id`, `cwd`, `model` (`_meta["evomix/model"]`), `permission_mode`
//!   (`_meta["evomix/permissionMode"]`, default `"manual"`), `mcp_servers` (stdio servers only).
//! - `settings_path`: existing `0600` hook settings JSON path to pass via `--settings`.
//! - `updates`: `UpdateSender` for ordered `session/update` notifications (protocol forwards only
//!   core M1 `SessionUpdate` variants and drops unadvertised/capability-gated ones).
//! - `tools`: `ToolHandle` for JSONL and PostToolUse coordination. For each JSONL `tool_use` block call
//!   `tools.bind_tool_use(tool_use_id, name, input).await` (idempotent: it announces a missing
//!   `tool_call` and binds the alias). For each `tool_result` block call
//!   `tools.complete_tool(tool_use_id, is_error, text, raw).await` (idempotent: a tool that is already
//!   completed ignores it, so our denial reason survives the CLI's built-in template text).
//!   `register_tool_use_id` is only the synchronous pool insert used by the PreToolUse path, so a later
//!   `PermissionRequest` pairs without a synthetic id. `PostToolUse` and `PostToolUseFailure` carry the
//!   exact `tool_use_id`; handle `tool_response` as `Value` (object, array, string or null). Orphan
//!   `tool_result` rows (`is_error: true` with no `tool_call` yet, e.g. pre-hook validation failures)
//!   go through `tools.fail_orphan_tool(...)`, which announces a `failed` `tool_call` without disturbing
//!   the FIFO queues.
//! - `hook_events`: bounded `HookEventStream` of non-permission hooks from the 11 configured hooks:
//!   `SessionStart`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `MessageDisplay`, `Stop`,
//!   `StopFailure`, `Interrupt`, `SubagentStart`, `SubagentStop`. `PermissionRequest` hooks are
//!   handled end-to-end by `src/acp/` — driver must NOT send `session/request_permission` itself.
//!   `PreToolUse`/`PostToolUse`/`PostToolUseFailure` also update `ToolHandle` automatically.
//!   Backpressure: non-droppable overflow returns HTTP 503 and sets `hook_events.fault_reason()` /
//!   `fault_watch()` (driver should abort session on ingress fault); only non-final `MessageDisplay`
//!   deltas may drop under load. Hook structs expose `session_id`, `prompt_id: Option<String>` and
//!   unmodeled fields in `extra` (`model`, `context_window`, `effort`, `mcp_server`...).
//!
//! # Driver responsibilities for streaming and JSONL
//!
//! `MessageDisplay` arrives out of order (`index` order; `final=true, delta=""` may arrive first):
//! reorder by `(session_id, message_id, index)` with gap buffering and reconcile per `message_id`
//! (text→tool→text segments have distinct `message_id`s); `Stop.last_assistant_message` is only the
//! last text segment — never reconcile a whole turn against it. `thinking` from JSONL `assistant`
//! lines only; dedupe JSONL rows by row `uuid` (only `type` `user`/`assistant`, never `message.id`,
//! ignore `api-request-blob` etc.). User prompt rows for replay/echo must satisfy `type == "user"`,
//! `isSidechain != true`, `isMeta != true` and `rowSource` absent/null (`rowSource: "harness"` are
//! `[Request interrupted...]` markers, `rowSource: "local"` are `!` bash echoes); strip
//! `<pasted_content id="XXXX">...</pasted_content id="XXXX">` wrappers by matching id. Convert
//! `<@path>` to plain `path` (never `@path`) and never prepend prefixes to user text.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use agent_client_protocol::v1::schema::{ContentBlock, McpServerStdio, SessionId, SessionUpdate};

use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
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
}

/// An actionable backend error. Never carries secrets or tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError {
    pub kind: DriverErrorKind,
    pub message: String,
    pub detail: String,
    pub hook_kind: Option<String>,
}

impl DriverError {
    pub fn general(message: impl Into<String>) -> Self {
        Self {
            kind: DriverErrorKind::General,
            message: message.into(),
            detail: String::new(),
            hook_kind: None,
        }
    }

    pub fn rate_limit(detail: impl Into<String>) -> Self {
        Self {
            kind: DriverErrorKind::RateLimit,
            message: "Model API error: rate_limit".into(),
            detail: detail.into(),
            hook_kind: Some("rate_limit".into()),
        }
    }

    pub fn auth_required(detail: impl Into<String>) -> Self {
        Self {
            kind: DriverErrorKind::Authentication,
            message: "Authentication required".into(),
            detail: detail.into(),
            hook_kind: Some("authentication_failed".into()),
        }
    }

    pub fn session_not_found(detail: impl Into<String>) -> Self {
        Self {
            kind: DriverErrorKind::SessionNotFound,
            message: "Session not found".into(),
            detail: detail.into(),
            hook_kind: None,
        }
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self {
            kind: DriverErrorKind::Cancelled,
            message: message.into(),
            detail: String::new(),
            hook_kind: None,
        }
    }

    /// Builds the error for a `StopFailure` `error` field value from Claude Code hooks.
    pub fn model_error(hook_kind: &str, detail: &str) -> Self {
        match hook_kind {
            "rate_limit" => Self::rate_limit(detail.to_owned()),
            "authentication_failed" => Self::auth_required(detail.to_owned()),
            other => Self {
                kind: DriverErrorKind::General,
                message: format!("Model API error: {other}"),
                detail: detail.to_owned(),
                hook_kind: Some(other.to_owned()),
            },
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
    pub session_id: SessionId,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub permission_mode: String,
    pub mcp_servers: Vec<McpServerStdio>,
    pub settings_path: PathBuf,
    pub updates: UpdateSender,
    pub tools: ToolHandle,
    pub hook_events: HookEventStream,
}

/// A loaded session together with its history to replay before the `session/load` response.
pub struct LoadedSession {
    pub session: Box<dyn DriverSession>,
    pub history: Vec<SessionUpdate>,
}

/// Factory creating or restoring backend sessions for one ACP connection.
pub trait Driver: Send + Sync + 'static {
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>>;

    fn load_session(&self, spec: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>>;

    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>>;
}

/// One live backend session. Implementations use interior mutability, never locking across turns.
pub trait DriverSession: Send + Sync + 'static {
    fn prompt(&self, prompt: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>>;

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>>;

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
