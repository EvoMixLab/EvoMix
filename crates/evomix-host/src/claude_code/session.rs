//! One running Claude Code session: starting it on a terminal, and closing it.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::ContentBlock;

use crate::Environment;
use crate::Program;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::launch::{self, Launched};
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::Runtime;

/// A live Claude Code session.
pub(crate) struct ClaudeSession {
    runtime: Arc<Runtime>,
    _hooks: HookEventStream,
    _updates: UpdateSender,
    _tools: ToolHandle,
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
    let mut launched = launch::start(&program, &spec).await?;
    let session_id = spec.session_id.0.to_string();
    let mut hook_events = spec.hook_events;
    match wait_ready(&mut launched, &mut hook_events, &session_id, ready_timeout).await? {
        Startup::Ready => {
            let runtime = launched.guard.disarm(launched.pty)?;
            Ok(ClaudeSession {
                runtime,
                _hooks: hook_events,
                _updates: spec.updates,
                _tools: spec.tools,
            })
        }
        Startup::Exited => Err(exited(launched).await),
        Startup::NotReady {
            session_started,
            asked,
            idle,
        } => Err(not_ready(launched, session_started, idle, asked, ready_timeout).await),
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

/// Waits until the launched Claude Code can take a message.
async fn wait_ready(
    launched: &mut Launched,
    hooks: &mut HookEventStream,
    session_id: &str,
    ready_timeout: Duration,
) -> Result<Startup, DriverError> {
    let Some(process) = launched.guard.process_mut() else {
        return Err(launch::lost_process());
    };
    Ok(ready::wait(
        process,
        hooks,
        &mut launched.signs,
        session_id,
        ready_timeout,
    )
    .await)
}

/// The error for a start whose process ended before it was ready.
async fn exited(launched: Launched) -> DriverError {
    let (ended, output) = launched.end().await;
    match ended {
        Ok(end) => ready::exited(&end, &output),
        Err(error) => failure(
            "startup_exited",
            format!("Claude Code ended before it was ready and could not be removed: {error}"),
        ),
    }
}

/// The error for a start that did not become ready while its process kept running.
async fn not_ready(
    launched: Launched,
    session_started: bool,
    idle: bool,
    asked: bool,
    ready_timeout: Duration,
) -> DriverError {
    let (ended, _output) = launched.end().await;
    let mut error = ready::not_ready(session_started, idle, asked, ready_timeout);
    if let Err(problem) = ended {
        error.message = format!("{} {}", error.message, problem.message);
    }
    error
}

impl DriverSession for ClaudeSession {
    fn prompt(
        &self,
        _blocks: Vec<ContentBlock>,
    ) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(async {
            Err(DriverError::general(
                "Sending messages to Claude Code is not available yet",
            ))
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
