//! One running Claude Code session: starting it on a terminal, its turns and its close.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, SessionUpdate};

use crate::Environment;
use crate::Program;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_code::ClaudeCode;
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::history;
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::{CLOSE_TIMEOUT, Runtime};
use crate::claude_code::starting::Starting;
use crate::claude_code::state::Shared;
use crate::claude_code::text::CleanedText;
use crate::claude_code::turn::TurnEnd;
use crate::claude_pty::transcript::Record;

/// A live Claude Code session.
pub(crate) struct ClaudeSession {
    pub(super) runtime: Arc<Runtime>,
    pub(super) shared: Arc<Shared>,
    /// How long Claude Code has to accept a message before it is ended.
    pub(super) accept_timeout: Duration,
    /// How long Claude Code has after `state=working` until its `UserPromptSubmit` hook must come.
    pub(super) hooks_timeout: Duration,
}

/// How often the send key is pressed again while Claude Code has not accepted the message.
const KEY_REPEAT: Duration = Duration::from_millis(250);

/// What a prompt says once Claude Code has ended.
const ENDED: &str = "Claude Code has ended. Resume the session to continue.";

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
    driver: &ClaudeCode,
    spec: SessionSpec,
) -> Result<ClaudeSession, DriverError> {
    let (session, _) = start_with(driver, spec, Start::New).await?;
    Ok(session)
}

/// Continues the conversation `spec` names, without showing what it holds already.
pub(crate) async fn resume(
    driver: &ClaudeCode,
    spec: SessionSpec,
) -> Result<ClaudeSession, DriverError> {
    let (session, _) = start_with(driver, spec, Start::Resume).await?;
    Ok(session)
}

/// Continues the conversation `spec` names and returns its history to show before it goes on.
pub(crate) async fn load(
    driver: &ClaudeCode,
    spec: SessionSpec,
) -> Result<(ClaudeSession, Vec<SessionUpdate>), DriverError> {
    let (session, records) = start_with(driver, spec, Start::Load).await?;
    Ok((session, history::updates(&records)))
}

async fn start_with(
    driver: &ClaudeCode,
    spec: SessionSpec,
    start: Start,
) -> Result<(ClaudeSession, Vec<Record>), DriverError> {
    if !spec.mcp_servers.is_empty() {
        return Err(DriverError::invalid_params(
            "MCP servers are not supported yet; configure them in Claude Code's own settings instead",
        ));
    }
    refuse_environment(&driver.environment)?;
    let program = command::find(&driver.environment).await?;
    refuse_child_session(&driver.environment, &program)?;
    let launch_command = match start {
        Start::New => command::new_session(&program, &spec),
        Start::Resume | Start::Load => command::resume(&program, &spec),
    };
    let session_id = spec.session_id.0.to_string();
    let mut starting = Starting::spawn(
        &launch_command,
        spec,
        driver.accept_timeout,
        driver.hooks_timeout,
    )
    .await?;
    match starting.wait(&session_id, driver.ready_timeout).await? {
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
            .not_ready(session_started, idle, asked, driver.ready_timeout)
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

impl ClaudeSession {
    /// Sends the message and waits for the end of the turn it starts. A turn that ends before
    /// Claude Code accepted the message ends the prompt with that end.
    async fn run_prompt(&self, text: &CleanedText) -> Result<TurnOutcome, DriverError> {
        let mut turn = self.shared.turns().begin()?;
        self.shared.begin_turn().await;
        self.shared.expect_prompt(text);
        let deadline = tokio::time::Instant::now() + self.accept_timeout;
        let sent = tokio::select! {
            result = self.send_prompt(text, deadline) => result,
            end = turn.wait() => {
                self.shared.clear_prompt();
                return self.finish(end).await;
            }
        };
        self.shared.clear_prompt();
        if let Err(error) = sent {
            if error.hook_kind.as_deref() == Some("write_failed") {
                // A key written to a terminal whose Claude Code is gone fails before the
                // supervisor has said how it ended; that end is the error the person needs.
                let grace = CLOSE_TIMEOUT + Duration::from_secs(1);
                if let Ok(end) = tokio::time::timeout(grace, turn.wait()).await {
                    return self.finish(end).await;
                }
            }
            self.shared.abandon_turn().await;
            return Err(error);
        }
        self.finish(turn.wait().await).await
    }

    /// Pastes the message and presses the key that sends it until Claude Code accepts it: the
    /// first key right after the paste, then one every 250 ms. Claude Code drops the key while it
    /// reads a picture in the message, and a key too many does nothing. A message Claude Code has
    /// not accepted by `deadline` ends Claude Code.
    async fn send_prompt(
        &self,
        text: &CleanedText,
        deadline: tokio::time::Instant,
    ) -> Result<(), DriverError> {
        let mut accepted = self.shared.acceptance();
        let seen = *accepted.borrow();
        match tokio::time::timeout_at(deadline, self.shared.writer.paste(text)).await {
            Ok(result) => result?,
            Err(_) => return Err(self.not_accepted().await),
        }
        let mut working = self.shared.working_reports();
        let mut hooks_deadline: Option<tokio::time::Instant> = None;
        loop {
            if *accepted.borrow() != seen {
                return Ok(());
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(self.not_accepted().await);
            }
            if hooks_deadline.is_some_and(|hooks| now >= hooks) {
                return Err(self.hooks_unreachable().await);
            }
            match tokio::time::timeout_at(deadline, self.shared.writer.send_key()).await {
                Ok(result) => result?,
                Err(_) => return Err(self.not_accepted().await),
            }
            let next = (tokio::time::Instant::now() + KEY_REPEAT)
                .min(deadline)
                .min(hooks_deadline.unwrap_or(deadline));
            tokio::select! {
                () = tokio::time::sleep_until(next) => {}
                changed = accepted.changed() => {
                    if changed.is_err() {
                        return Err(DriverError::session_not_found(ENDED));
                    }
                }
                changed = working.changed() => {
                    if changed.is_err() {
                        return Err(DriverError::session_not_found(ENDED));
                    }
                    working.borrow_and_update();
                    hooks_deadline
                        .get_or_insert(tokio::time::Instant::now() + self.hooks_timeout);
                }
            }
        }
    }

    /// Claude Code works on the message but its hooks do not reach EvoMix: the terminal reported
    /// `state=working` and no `UserPromptSubmit` came within the wait. Claude Code is ended and the
    /// prompt fails with `hooks_unreachable`.
    async fn hooks_unreachable(&self) -> DriverError {
        let waited = ready::seconds(self.hooks_timeout);
        let detail = format!(
            "Claude Code started working on the message, but its UserPromptSubmit hook did not reach EvoMix within {waited}, so EvoMix cannot see what Claude Code does. Add `http://127.0.0.1:*` to `allowedHttpHookUrls` in Claude Code's settings, then resume the session and send the message again."
        );
        self.shared.agent_ended(detail.clone()).await;
        let _ = self.runtime.begin_teardown();
        failure("hooks_unreachable", detail)
    }

    /// The message was never accepted: Claude Code is ended and the session is closed, and the
    /// prompt fails with `message_not_accepted`.
    async fn not_accepted(&self) -> DriverError {
        let waited = ready::seconds(self.accept_timeout);
        let detail = format!(
            "Claude Code did not accept the message within {waited} and was ended. Resume the session and send the message again."
        );
        self.shared.agent_ended(detail.clone()).await;
        let _ = self.runtime.begin_teardown();
        failure("message_not_accepted", detail)
    }

    /// Turns the end of the running turn into the prompt's answer.
    async fn finish(&self, end: TurnEnd) -> Result<TurnOutcome, DriverError> {
        match end {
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
    }
}

impl DriverSession for ClaudeSession {
    fn prompt(&self, blocks: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(async move {
            if self.shared.is_ended() {
                return Err(DriverError::session_not_found(ENDED));
            }
            let text = CleanedText::from_blocks(&blocks)?;
            if let Some(fault) = self.shared.fault() {
                return Err(failure(&fault.kind, fault.message));
            }
            self.run_prompt(&text).await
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
