//! One running Claude Code session: starting it on a terminal, its turns and its close.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use agent_client_protocol::v1::schema::ContentBlock;

use crate::Environment;
use crate::Program;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::hooks;
use crate::claude_code::launch::{self, Guard, OutputTail};
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::Runtime;
use crate::claude_code::state::{self, Shared};
use crate::claude_code::status::{Signs, TurnReport};
use crate::claude_code::text::CleanedText;
use crate::claude_code::transcript::Tailer;
use crate::claude_code::turn::TurnEnd;
use crate::claude_code::writer::Writer;
use crate::process::Process;
use crate::pty::Pty;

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
    if !spec.mcp_servers.is_empty() {
        return Err(DriverError::invalid_params(
            "MCP servers are not supported yet; configure them in Claude Code's own settings instead",
        ));
    }
    refuse_environment(environment)?;
    let program = command::find(environment).await?;
    refuse_child_session(environment, &program)?;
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
    let (turn_reports, reports_receiver) = mpsc::unbounded_channel();
    let (reader, signs) = launch::spawn_reader(pty.clone(), output.clone(), turn_reports);
    let mut starting = Starting {
        guard: Guard::new(process, reader),
        pty,
        output,
        signs,
        hook_events: spec.hook_events,
        reports_receiver,
        updates: spec.updates.clone(),
        tools: spec.tools.clone(),
    };
    let session_id = spec.session_id.0.to_string();
    match starting.wait(&session_id, ready_timeout).await? {
        Startup::Ready { transcript_path } => {
            let Some(transcript_path) = transcript_path else {
                return Err(failure(
                    "startup_failed",
                    "Claude Code did not say where its transcript is".to_owned(),
                ));
            };
            starting.begin(transcript_path)
        }
        Startup::Exited => Err(starting.exited().await),
        Startup::NotReady {
            session_started,
            asked,
            idle,
        } => Err(starting
            .not_ready(session_started, idle, asked, ready_timeout)
            .await),
    }
}

/// What a start owns until Claude Code is ready: the process, its terminal and what it showed.
struct Starting {
    guard: Guard,
    pty: Arc<Pty>,
    output: Arc<Mutex<OutputTail>>,
    signs: watch::Receiver<Signs>,
    hook_events: HookEventStream,
    reports_receiver: mpsc::UnboundedReceiver<TurnReport>,
    updates: UpdateSender,
    tools: ToolHandle,
}

impl Starting {
    /// Waits until Claude Code can take a message.
    async fn wait(
        &mut self,
        session_id: &str,
        ready_timeout: Duration,
    ) -> Result<Startup, DriverError> {
        let Some(process) = self.guard.process_mut() else {
            return Err(launch::lost_process());
        };
        Ok(ready::wait(
            process,
            &mut self.hook_events,
            &mut self.signs,
            session_id,
            ready_timeout,
        )
        .await)
    }

    /// Hands the ready process and its terminal to a running session.
    fn begin(self, transcript_path: String) -> Result<ClaudeSession, DriverError> {
        let (writer, writer_task) = Writer::start(self.pty.clone());
        let transcript_path = PathBuf::from(transcript_path);
        let shared = Arc::new(Shared::new(
            self.updates,
            self.tools,
            writer,
            transcript_path.clone(),
        ));
        let (tailer, tailer_task) = Tailer::start(transcript_path, 0, None, shared.clone());
        shared.attach_tailer(tailer);
        let hook_task = tokio::spawn(hooks::consume(self.hook_events, shared.clone()));
        let answer_task = tokio::spawn(state::answer_timer(shared.clone()));
        let turn_task = tokio::spawn(state::turn_timer(shared.clone()));
        let reports_task = tokio::spawn(state::turn_reports(self.reports_receiver, shared.clone()));
        let runtime = self.guard.disarm(launch::Running {
            pty: self.pty,
            shared: shared.clone(),
            output: self.output,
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

    /// Ends a start whose process ended before it was ready and returns the error to report.
    async fn exited(self) -> DriverError {
        let ended = self.guard.end().await;
        let output = launch::text_of(&self.output);
        match ended {
            Ok(end) => ready::exited(&end, &output),
            Err(error) => failure(
                "startup_exited",
                format!("Claude Code ended before it was ready and could not be removed: {error}"),
            ),
        }
    }

    /// Ends a start that did not become ready while its process kept running, and returns the
    /// error to report.
    async fn not_ready(
        self,
        session_started: bool,
        idle: bool,
        asked: bool,
        ready_timeout: Duration,
    ) -> DriverError {
        let ended = self.guard.end().await;
        let mut error = ready::not_ready(session_started, idle, asked, ready_timeout);
        if let Err(problem) = ended {
            error.message = format!("{} {}", error.message, problem.message);
        }
        error
    }
}

/// Refuses to start when the person's environment holds a variable that takes away what EvoMix
/// needs from Claude Code, before its version is looked up.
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
