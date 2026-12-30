//! One running Claude Code session: starting it on a terminal, and closing it.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::ContentBlock;
use tokio::net::unix::OwnedWriteHalf;
use tokio::task::JoinHandle;

use crate::Environment;
use crate::acp::driver::{BoxFuture, DriverError, DriverSession, SessionSpec, TurnOutcome};
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::runtime::Runtime;
use crate::process::Process;
use crate::pty::Pty;

/// The terminal size Claude Code starts with: large enough that its screen wraps little.
const ROWS: u16 = 50;
const COLS: u16 = 200;

/// The last bytes the terminal showed, kept to say what went wrong when Claude Code ends early.
const OUTPUT_TAIL: usize = 8 * 1024;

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
    let launch = command::new_session(&program, &spec);
    let (process, terminal) =
        Process::start_terminal(&launch, ROWS, COLS)
            .await
            .map_err(|error| {
                failure(
                    "startup_failed",
                    format!("EvoMix could not start Claude Code on a terminal: {error}"),
                )
            })?;
    let pty = Arc::new(terminal.master);
    let output = Arc::new(Mutex::new(OutputTail::default()));
    let reader = spawn_reader(pty.clone(), output.clone());
    let mut guard = Guard::new(process, terminal.stop, reader);
    let session_id = spec.session_id.0.to_string();
    let mut hooks = spec.hook_events;
    let Some(process) = guard.process.as_mut() else {
        return Err(lost_process());
    };
    let outcome = ready::wait(process, &pty, &mut hooks, &session_id, ready_timeout).await;
    match outcome {
        Startup::Ready => {
            let runtime = guard.disarm(pty)?;
            Ok(ClaudeSession {
                runtime,
                _hooks: hooks,
                _updates: spec.updates,
                _tools: spec.tools,
            })
        }
        Startup::Exited => {
            let Some(process) = guard.take_ended() else {
                return Err(lost_process());
            };
            let end = process.stop().await;
            guard.abort_tasks();
            let output = text_of(&output);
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

fn lost_process() -> DriverError {
    DriverError::general("the session start lost its process")
}

impl DriverSession for ClaudeSession {
    fn prompt(
        &self,
        _prompt: Vec<ContentBlock>,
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

/// Owns the process and its reader while a start waits; ends them when dropped before it is ready.
struct Guard {
    process: Option<Process>,
    stop: Option<OwnedWriteHalf>,
    tasks: Vec<JoinHandle<()>>,
}

impl Guard {
    fn new(process: Process, stop: OwnedWriteHalf, reader: JoinHandle<()>) -> Self {
        Self {
            process: Some(process),
            stop: Some(stop),
            tasks: vec![reader],
        }
    }

    /// Hands everything to the running session; nothing is cleaned up when the guard drops after this.
    fn disarm(mut self, pty: Arc<Pty>) -> Result<Arc<Runtime>, DriverError> {
        let process = self.process.take().ok_or_else(lost_process)?;
        let stop = self.stop.take();
        let tasks = std::mem::take(&mut self.tasks);
        Ok(Arc::new(Runtime::new(process, stop, tasks, pty)))
    }

    /// Takes the process of a start whose process has ended; the caller ends it and reaps it.
    fn take_ended(&mut self) -> Option<Process> {
        drop(self.stop.take());
        self.process.take()
    }

    fn abort_tasks(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let tasks = std::mem::take(&mut self.tasks);
        let Some(process) = self.process.take() else {
            for task in tasks {
                task.abort();
            }
            return;
        };
        let stop = self.stop.take();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    drop(stop);
                    let _ = process.stop().await;
                    for task in tasks {
                        task.abort();
                    }
                });
            }
            Err(_) => {
                drop(stop);
                drop(process);
                for task in tasks {
                    task.abort();
                }
            }
        }
    }
}

/// Drains the terminal, so that Claude Code never waits on a full terminal, and keeps the last bytes.
fn spawn_reader(pty: Arc<Pty>, output: Arc<Mutex<OutputTail>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut buffer = [0_u8; 4096];
        loop {
            match pty.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => output
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(&buffer[..count]),
                Err(error) => {
                    tracing::debug!(%error, "reading Claude Code's terminal ended");
                    break;
                }
            }
        }
    })
}

/// The last bytes the terminal showed.
#[derive(Default)]
struct OutputTail(Vec<u8>);

impl OutputTail {
    fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
        if self.0.len() > OUTPUT_TAIL {
            let excess = self.0.len() - OUTPUT_TAIL;
            self.0.drain(..excess);
        }
    }
}

fn text_of(output: &Mutex<OutputTail>) -> String {
    let bytes = output
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .0
        .clone();
    clean_terminal(&bytes)
}

/// Keeps the printable text of what the terminal showed, without its escape sequences.
fn clean_terminal(bytes: &[u8]) -> String {
    let text: Vec<char> = String::from_utf8_lossy(bytes).chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let character = text[index];
        index += 1;
        match character {
            '\u{1b}' => index = skip_escape(&text, index),
            '\r' => {}
            '\n' | '\t' => out.push(character),
            other if other.is_control() => {}
            other => out.push(other),
        }
    }
    out.trim().to_owned()
}

/// Skips the escape sequence that starts at `index`, just after the ESC, and returns where it ends.
fn skip_escape(text: &[char], mut index: usize) -> usize {
    let Some(&kind) = text.get(index) else {
        return index;
    };
    index += 1;
    match kind {
        '[' => {
            while let Some(&next) = text.get(index) {
                index += 1;
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
            index
        }
        ']' => {
            while let Some(&next) = text.get(index) {
                index += 1;
                if next == '\u{7}' {
                    break;
                }
                if next == '\u{1b}' && text.get(index) == Some(&'\\') {
                    index += 1;
                    break;
                }
            }
            index
        }
        _ => index,
    }
}
