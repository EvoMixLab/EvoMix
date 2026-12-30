//! One running Claude Code session: starting it on a terminal, its turns and its close.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use agent_client_protocol::v1::schema::ContentBlock;

use crate::Environment;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::hooks;
use crate::claude_code::launch::{self, Guard};
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::Runtime;
use crate::claude_code::state::{self, Shared};
use crate::claude_code::text::CleanedText;
use crate::claude_code::transcript::Tailer;
use crate::claude_code::turn::TurnEnd;
use crate::claude_code::writer::Writer;
use crate::process::Process;

/// The terminal size Claude Code starts with: large enough that its screen wraps little.
const ROWS: u16 = 50;
const COLS: u16 = 200;

/// A live Claude Code session.
pub(crate) struct ClaudeSession {
    runtime: Arc<Runtime>,
    shared: Arc<Shared>,
}

/// Starts `claude` for `spec` and waits until it can take a message.
pub(crate) async fn start(
    environment: &Environment,
    spec: SessionSpec,
    ready_timeout: Duration,
) -> Result<ClaudeSession, DriverError> {
    if environment
        .get("CLAUDE_CODE_SKIP_PROMPT_HISTORY")
        .is_some_and(|value| !value.is_empty())
    {
        return Err(failure(
            "claude_environment",
            "CLAUDE_CODE_SKIP_PROMPT_HISTORY is set, so Claude Code would keep no transcript. EvoMix needs the transcript to show and continue the session. Unset it and try again.".to_owned(),
        ));
    }
    if !spec.mcp_servers.is_empty() {
        return Err(DriverError::invalid_params(
            "MCP servers are not supported yet; configure them in Claude Code's own settings instead",
        ));
    }
    let program = command::find(environment).await?;
    let launch_command = command::new_session(&program, &spec);
    let (process, terminal) = Process::start_terminal(&launch_command, ROWS, COLS)
        .await
        .map_err(|error| {
            failure(
                "startup_failed",
                format!("EvoMix could not start Claude Code on a terminal: {error}"),
            )
        })?;
    let pty = Arc::new(terminal.master);
    let output = launch::output_tail();
    let (done_reports, done_receiver) = mpsc::unbounded_channel();
    let (reader, mut idle) = launch::spawn_reader(pty.clone(), output.clone(), done_reports);
    let mut guard = Guard::new(process, terminal.stop, reader);
    let session_id = spec.session_id.0.to_string();
    let mut hook_events = spec.hook_events;
    let Some(process) = guard.process_mut() else {
        return Err(launch::lost_process());
    };
    let outcome = ready::wait(
        process,
        &mut hook_events,
        &mut idle,
        &session_id,
        ready_timeout,
    )
    .await;
    match outcome {
        Startup::Ready { transcript_path } => {
            let Some(transcript_path) = transcript_path else {
                return Err(failure(
                    "startup_failed",
                    "Claude Code did not say where its transcript is".to_owned(),
                ));
            };
            let (writer, writer_task) = Writer::start(pty.clone());
            let transcript_path = PathBuf::from(transcript_path);
            let shared = Arc::new(Shared::new(
                spec.updates.clone(),
                spec.tools.clone(),
                writer,
                transcript_path.clone(),
            ));
            let (tailer, tailer_task) = Tailer::start(transcript_path, 0, shared.clone());
            shared.attach_tailer(tailer);
            let hook_task = tokio::spawn(hooks::consume(hook_events, shared.clone()));
            let answer_task = tokio::spawn(state::answer_timer(shared.clone()));
            let turn_task = tokio::spawn(state::turn_timer(shared.clone()));
            let reports_task =
                tokio::spawn(state::state_done_reports(done_receiver, shared.clone()));
            let runtime = guard.disarm(launch::Running {
                pty,
                shared: shared.clone(),
                output,
                tasks: vec![
                    writer_task,
                    tailer_task,
                    answer_task,
                    turn_task,
                    reports_task,
                ],
                hook_task,
            })?;
            Ok(ClaudeSession { runtime, shared })
        }
        Startup::Exited => {
            let Some(process) = guard.take_ended() else {
                return Err(launch::lost_process());
            };
            let end = process.stop().await;
            guard.abort_tasks();
            let output = launch::text_of(&output);
            Err(match end {
                Ok(end) => ready::exited(&end, &output),
                Err(error) => failure(
                    "startup_exited",
                    format!(
                        "Claude Code ended before it was ready and could not be removed: {error}"
                    ),
                ),
            })
        }
        Startup::NotReady { session_started } => {
            Err(ready::not_ready(session_started, ready_timeout))
        }
    }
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
