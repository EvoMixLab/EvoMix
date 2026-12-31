//! One running Claude Code session: starting it on a terminal, its turns and its close.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, SessionUpdate};

use crate::Environment;
use crate::Program;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::history;
use crate::claude_code::ready::Startup;
use crate::claude_code::runtime::Runtime;
use crate::claude_code::starting::Starting;
use crate::claude_code::state::Shared;
use crate::claude_code::text::CleanedText;
use crate::claude_code::turn::TurnEnd;
use crate::claude_pty::transcript::Record;

/// A live Claude Code session.
pub(crate) struct ClaudeSession {
    pub(super) runtime: Arc<Runtime>,
    pub(super) shared: Arc<Shared>,
}

/// How a session's Claude Code starts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    /// A new conversation under the session's id.
    New,
    /// The conversation the session's id names, which Claude Code continues in its own record.
    Resume,
    /// The conversation the session's id names, with its history to show before it goes on.
    Load,
}

/// Starts `claude` for `spec` and waits until it can take a message.
pub(crate) async fn start(
    environment: &Environment,
    spec: SessionSpec,
    ready_timeout: Duration,
) -> Result<ClaudeSession, DriverError> {
    let (session, _) = start_with(environment, spec, ready_timeout, Start::New).await?;
    Ok(session)
}

/// Continues the conversation `spec` names, without showing what it holds already.
pub(crate) async fn resume(
    environment: &Environment,
    spec: SessionSpec,
    ready_timeout: Duration,
) -> Result<ClaudeSession, DriverError> {
    let (session, _) = start_with(environment, spec, ready_timeout, Start::Resume).await?;
    Ok(session)
}

/// Continues the conversation `spec` names and returns its history to show before it goes on.
pub(crate) async fn load(
    environment: &Environment,
    spec: SessionSpec,
    ready_timeout: Duration,
) -> Result<(ClaudeSession, Vec<SessionUpdate>), DriverError> {
    let (session, records) = start_with(environment, spec, ready_timeout, Start::Load).await?;
    Ok((session, history::updates(&records)))
}

async fn start_with(
    environment: &Environment,
    spec: SessionSpec,
    ready_timeout: Duration,
    start: Start,
) -> Result<(ClaudeSession, Vec<Record>), DriverError> {
    if !spec.mcp_servers.is_empty() {
        return Err(DriverError::invalid_params(
            "MCP servers are not supported yet; configure them in Claude Code's own settings instead",
        ));
    }
    refuse_environment(environment)?;
    let program = command::find(environment).await?;
    refuse_child_session(environment, &program)?;
    let launch_command = match start {
        Start::New => command::new_session(&program, &spec),
        Start::Resume | Start::Load => command::resume(&program, &spec),
    };
    let session_id = spec.session_id.0.to_string();
    let mut starting = Starting::spawn(&launch_command, spec).await?;
    match starting.wait(&session_id, ready_timeout).await? {
        Startup::Ready {
            transcript_path,
            transcript_len,
            transcript_ino,
        } => {
            let Some(transcript_path) = transcript_path else {
                return Err(failure(
                    "startup_failed",
                    "Claude Code did not say where its transcript is".to_owned(),
                ));
            };
            starting
                .begin(transcript_path, transcript_len, transcript_ino, start)
                .await
        }
        Startup::Exited => Err(starting.exited(start, &session_id).await),
        Startup::NotReady {
            session_started,
            asked,
            idle,
        } => Err(starting
            .not_ready(session_started, idle, asked, ready_timeout)
            .await),
    }
}

/// Refuses to start when the person's environment holds a variable that takes away what EvoMix
/// needs from Claude Code, whatever its version.
fn refuse_environment(environment: &Environment) -> Result<(), DriverError> {
    if is_set(environment, "CLAUDE_CODE_SKIP_PROMPT_HISTORY") {
        return Err(failure(
            "claude_environment",
            "CLAUDE_CODE_SKIP_PROMPT_HISTORY is set, so Claude Code would keep no transcript. EvoMix needs the transcript to show and continue the session. Unset it and try again.".to_owned(),
        ));
    }
    if is_set(environment, "CLAUDE_CODE_DISABLE_TERMINAL_TITLE") {
        return Err(failure(
            "claude_environment",
            "CLAUDE_CODE_DISABLE_TERMINAL_TITLE is set, so Claude Code would not report its state and EvoMix could not tell when it is ready. Unset it and try again.".to_owned(),
        ));
    }
    Ok(())
}

/// Refuses to start when a variable keeps Claude Code from saving the transcript before 2.1.337.
fn refuse_child_session(environment: &Environment, program: &Program) -> Result<(), DriverError> {
    if program.version < command::CHILD_SESSION_SAVED_FROM
        && is_set(environment, "CLAUDE_CODE_CHILD_SESSION")
    {
        return Err(failure(
            "claude_environment",
            format!(
                "CLAUDE_CODE_CHILD_SESSION is set, and Claude Code {} does not save a session that was started inside another one, so EvoMix would have no transcript. Unset it, or update Claude Code to {} or later, and try again.",
                program.version,
                command::CHILD_SESSION_SAVED_FROM
            ),
        ));
    }
    Ok(())
}

fn is_set(environment: &Environment, name: &str) -> bool {
    environment.get(name).is_some_and(|value| !value.is_empty())
}

impl DriverSession for ClaudeSession {
    fn prompt(&self, blocks: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(async move {
            if self.shared.is_ended() {
                return Err(DriverError::session_not_found(
                    "Claude Code has ended. Resume the session to continue.",
                ));
            }
            let text = CleanedText::from_blocks(&blocks)?;
            if let Some(fault) = self.shared.fault() {
                return Err(failure(&fault.kind, fault.message));
            }
            let turn = self.shared.turns().begin()?;
            self.shared.begin_turn().await;
            if let Err(error) = self.shared.writer.prompt(&text).await {
                self.shared.abandon_turn().await;
                return Err(error);
            }
            match turn.wait().await {
                TurnEnd::Fault(fault) => {
                    self.shared.finish_turn(false).await;
                    let _ = self.shared.updates.flush().await;
                    Err(failure(&fault.kind, fault.message))
                }
                TurnEnd::AgentEnded(detail) => {
                    let _ = self.shared.updates.flush().await;
                    Err(failure("agent_ended", detail))
                }
                TurnEnd::NotSaved { prompt_id } => {
                    self.shared
                        .end_display(prompt_id.as_deref().unwrap_or_default())
                        .await;
                    self.shared.finish_turn(false).await;
                    let _ = self.shared.updates.flush().await;
                    Err(failure("not_saved", self.shared.not_saved_message()))
                }
                TurnEnd::Signal { prompt_id, signal } => {
                    self.shared
                        .end_display(prompt_id.as_deref().unwrap_or_default())
                        .await;
                    let normal = matches!(signal, TurnEndSignal::Stop { .. });
                    self.shared.finish_turn(normal).await;
                    let outcome = map_turn_end(&signal, false);
                    if let Err(error) = self.shared.updates.flush().await {
                        tracing::warn!(%error, "session updates could not be flushed");
                    }
                    outcome
                }
            }
        })
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async move { self.runtime.close().await })
    }
}

/// A session dropped without `close` ends its runtime too.
impl Drop for ClaudeSession {
    fn drop(&mut self) {
        self.runtime.begin_teardown();
    }
}
