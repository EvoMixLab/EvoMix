//! One running Claude Code session: starting it on a terminal, and closing it.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::ContentBlock;

use crate::Environment;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::launch::{self, Guard};
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::Runtime;
use crate::process::Process;

/// The terminal size Claude Code starts with: large enough that its screen wraps little.
const ROWS: u16 = 50;
const COLS: u16 = 200;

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
    let (reader, mut idle) = launch::spawn_reader(pty.clone(), output.clone());
    let mut guard = Guard::new(process, reader);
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
        Startup::Ready => {
            let runtime = guard.disarm(pty)?;
            Ok(ClaudeSession {
                runtime,
                _hooks: hook_events,
                _updates: spec.updates,
                _tools: spec.tools,
            })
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
