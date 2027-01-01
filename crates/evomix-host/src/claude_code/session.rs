//! One running Claude Code session: starting it on a terminal, its turns and its close.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, SessionUpdate};

use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_code::ClaudeCode;
use crate::claude_code::cancel::Canceller;
use crate::claude_code::command;
use crate::claude_code::history;
use crate::claude_code::mcp;
use crate::claude_code::ready::Startup;
use crate::claude_code::runtime::{CLOSE_TIMEOUT, Runtime};
use crate::claude_code::send::SendFailure;
use crate::claude_code::starting::Starting;
use crate::claude_code::state::Shared;
use crate::claude_code::text::CleanedText;
use crate::claude_code::turn::{TurnEnd, TurnGuard};
use crate::claude_code::{failure, failure_advice, fault_failure};
use crate::claude_pty::transcript::Record;

/// A live Claude Code session.
pub(crate) struct ClaudeSession {
    pub(super) runtime: Arc<Runtime>,
    pub(super) shared: Arc<Shared>,
    /// How long Claude Code has to accept a message before it is ended.
    pub(super) accept_timeout: Duration,
    /// How long Claude Code has after `state=working` until its `UserPromptSubmit` hook must come.
    pub(super) hooks_timeout: Duration,
    pub(super) canceller: Canceller,
}

/// What a prompt says once Claude Code has ended.
pub(super) const ENDED: &str = "Claude Code has ended. Resume the session to continue.";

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
    command::refuse_environment(&driver.environment)?;
    let program = match driver.program.as_ref() {
        Some(program) => {
            command::check_version(program)?;
            program.clone()
        }
        None => command::find(&driver.environment).await?,
    };
    command::refuse_child_session(&driver.environment, &program)?;
    let mcp_config = mcp::write_config(&spec).await?;
    let launch_command = match start {
        Start::New => command::new_session(&program, &spec, mcp_config.as_deref()),
        Start::Resume | Start::Load => command::resume(&program, &spec, mcp_config.as_deref()),
    };
    let session_id = spec.session_id.0.to_string();
    let mut starting = Starting::spawn(
        &launch_command,
        spec,
        driver.accept_timeout,
        driver.hooks_timeout,
        driver.cancel_fallback,
    )
    .await?;
    match starting.wait(&session_id, driver.ready_timeout).await? {
        Startup::Ready(transcript) => starting.begin(transcript, start).await,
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

impl ClaudeSession {
    /// Checks the message and takes the turn's slot before the future is polled, so a cancel
    /// that the server sends right after it starts the prompt still finds the turn.
    fn start_prompt(
        &self,
        blocks: &[ContentBlock],
    ) -> Result<(CleanedText, TurnGuard), DriverError> {
        if self.shared.is_ended() {
            return Err(DriverError::session_not_found(ENDED));
        }
        let text = CleanedText::from_blocks(blocks)?;
        if let Some(fault) = self.shared.fault() {
            return Err(fault_failure(&fault));
        }
        let turn = self.shared.turns().begin()?;
        Ok((text, turn))
    }

    /// Sends the message and waits for the end of the turn it starts. Until Claude Code has
    /// accepted the message, an end of a turn is the end of other work and does not end the
    /// prompt; only the end of Claude Code itself or a fault does. The message stays pending
    /// until the prompt is over, so its `user` row can claim the open text after the hook accepted
    /// it. A turn that ends in the same tick as the send's failure does not hide the failure.
    async fn run_prompt(
        &self,
        text: &CleanedText,
        mut turn: TurnGuard,
    ) -> Result<TurnOutcome, DriverError> {
        self.shared.begin_turn().await;
        self.shared.expect_prompt(text);
        let deadline = tokio::time::Instant::now() + self.accept_timeout;
        let mut sending = std::pin::pin!(self.send_prompt(text, deadline));
        let sent = loop {
            tokio::select! {
                // The send is polled first, so a turn end ready in the same poll cannot win over
                // the error of a message that was never accepted.
                biased;
                result = sending.as_mut() => break result,
                end = turn.wait() => {
                    if end.other_work().is_none() {
                        return self.finish(end).await;
                    }
                    self.shared.finish_other_work(&end).await;
                }
            }
        };
        match sent {
            Ok(()) => {
                if self.shared.message_accepted().await {
                    // An end of other work that was ready in the same poll as the acceptance is
                    // settled first; the prompt waits for the end of its own turn. A fault or the
                    // end of Claude Code ends the prompt as it is.
                    let end = turn.wait().await;
                    if end.other_work().is_none() {
                        return self.finish(end).await;
                    }
                    self.shared.finish_other_work(&end).await;
                    self.shared.message_accepted().await;
                }
                self.finish(turn.wait().await).await
            }
            Err(SendFailure::Write(error)) => self.after_write_failed(error, &mut turn).await,
            Err(SendFailure::End {
                kind,
                detail,
                advice,
            }) => {
                // Ending Claude Code here, after the select, keeps the turn end it sets out of
                // the select's branches.
                self.shared.agent_ended(detail.clone()).await;
                let _ = self.runtime.begin_teardown();
                self.shared.abandon_turn().await;
                self.shared.clear_prompt();
                Err(failure_advice(kind, detail, &advice))
            }
        }
    }

    /// A write failed. A key written to a terminal whose Claude Code is gone fails before the
    /// supervisor has said how it ended; that end is the error the person needs.
    async fn after_write_failed(
        &self,
        error: DriverError,
        turn: &mut TurnGuard,
    ) -> Result<TurnOutcome, DriverError> {
        if error.hook_kind.as_deref() == Some("write_failed") {
            let grace = CLOSE_TIMEOUT + Duration::from_secs(1);
            if let Ok(end) = tokio::time::timeout(grace, turn.wait()).await {
                return self.finish(end).await;
            }
        }
        self.shared.abandon_turn().await;
        self.shared.clear_prompt();
        Err(error)
    }

    /// Turns the end of the running turn into the prompt's answer.
    async fn finish(&self, end: TurnEnd) -> Result<TurnOutcome, DriverError> {
        self.shared.clear_prompt();
        let own = self.shared.own_outcome(&end);
        let ended_prompt = end.prompt_id().map(str::to_owned);
        self.shared.remember_prompt_ended(end.prompt_id());
        let result = match end {
            TurnEnd::Fault(fault) => {
                self.shared.finish_turn(false).await;
                let _ = self.shared.updates.flush().await;
                Err(fault_failure(&fault))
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
                Err(failure_advice(
                    "not_saved",
                    self.shared.not_saved_detail(),
                    "Check that the disk has free space and that the folder is writable, then try again.",
                ))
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
        };
        // Work that Claude Code started itself also ends when the prompt's turn ends for good,
        // but not the work that began while this turn was finishing.
        self.shared
            .end_own_work_with_prompt(ended_prompt.as_deref(), own)
            .await;
        result
    }
}

impl DriverSession for ClaudeSession {
    fn prompt(&self, blocks: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        let started = self.start_prompt(&blocks);
        Box::pin(async move {
            let (text, turn) = started?;
            self.run_prompt(&text, turn).await
        })
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async move { self.canceller.cancel().await })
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
