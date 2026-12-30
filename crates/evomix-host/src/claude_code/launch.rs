//! Starting Claude Code on a terminal: what owns it until it is ready, and what the terminal showed.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::Program;
use crate::acp::driver::{DriverError, SessionSpec};
use crate::claude_code::command;
use crate::claude_code::failure;
use crate::claude_code::runtime::{CLOSE_TIMEOUT, Runtime, close_end};
use crate::claude_code::status::{self, Signs, Status};
use crate::process::{End, Process};
use crate::pty::Pty;

/// The terminal size Claude Code starts with: large enough that its screen wraps little.
const ROWS: u16 = 50;
const COLS: u16 = 200;

/// The last bytes the terminal showed, kept to say what went wrong when Claude Code ends early.
const OUTPUT_TAIL: usize = 8 * 1024;

/// How long the reader gets to drain the closed terminal before it is stopped.
const DRAIN_WAIT: Duration = Duration::from_secs(1);

pub(crate) fn lost_process() -> DriverError {
    DriverError::general("the session start lost its process")
}

/// The last bytes the terminal showed.
#[derive(Default)]
pub(crate) struct OutputTail(Vec<u8>);

impl OutputTail {
    fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
        if self.0.len() > OUTPUT_TAIL {
            let excess = self.0.len() - OUTPUT_TAIL;
            self.0.drain(..excess);
        }
    }
}

pub(crate) fn output_tail() -> Arc<Mutex<OutputTail>> {
    Arc::new(Mutex::new(OutputTail::default()))
}

/// A started Claude Code whose readiness has not been decided yet.
pub(crate) struct Launched {
    pub(crate) guard: Guard,
    pub(crate) pty: Arc<Pty>,
    pub(crate) output: Arc<Mutex<OutputTail>>,
    pub(crate) signs: watch::Receiver<Signs>,
}

/// Starts `claude` for `spec` on a terminal of its own.
pub(crate) async fn start(program: &Program, spec: &SessionSpec) -> Result<Launched, DriverError> {
    let command = command::new_session(program, spec);
    let (process, terminal) = Process::start_terminal(&command, ROWS, COLS)
        .await
        .map_err(|error| {
            failure(
                "startup_failed",
                format!("EvoMix could not start Claude Code on a terminal: {error}"),
            )
        })?;
    let pty = Arc::new(terminal.master);
    let output = output_tail();
    let (reader, signs) = spawn_reader(pty.clone(), output.clone());
    Ok(Launched {
        guard: Guard::new(process, reader),
        pty,
        output,
        signs,
    })
}

impl Launched {
    /// Ends a start that did not become ready: stops the process, waits until it is gone and the
    /// reader has drained the closed terminal, and returns how it ended and what the terminal
    /// showed.
    pub(crate) async fn end(self) -> (Result<End, DriverError>, String) {
        let ended = self.guard.end().await;
        (ended, text_of(&self.output))
    }
}

/// Drains the terminal, so that Claude Code never waits on a full terminal, and keeps the last
/// bytes. It answers the status protocol's question until Claude Code first reports `state=idle`
/// (the signs turn `idle` then), so that before ready only the reader writes to the terminal and
/// after it only the writer.
pub(crate) fn spawn_reader(
    pty: Arc<Pty>,
    output: Arc<Mutex<OutputTail>>,
) -> (JoinHandle<()>, watch::Receiver<Signs>) {
    let (signs, signs_rx) = watch::channel(Signs::default());
    let task = tokio::spawn(async move {
        let mut status = Status::new();
        let mut shown = Signs::default();
        let mut buffer = [0_u8; 4096];
        loop {
            match pty.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => {
                    output
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(&buffer[..count]);
                    let fed = status.feed(&buffer[..count]);
                    if fed.answer {
                        shown.asked = true;
                        if let Err(error) = pty.write_all(status::ANSWER).await {
                            tracing::warn!(%error, "the answer to Claude Code's status question did not go out");
                        }
                    }
                    if fed.idle_now {
                        shown.idle = true;
                    }
                    if *signs.borrow() != shown {
                        let _ = signs.send(shown);
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "reading Claude Code's terminal ended");
                    break;
                }
            }
        }
    });
    (task, signs_rx)
}

/// The readable text of what the terminal showed.
pub(crate) fn text_of(output: &Mutex<OutputTail>) -> String {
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

/// Owns the process and its reader while a start waits; ends them when dropped before it is ready.
pub(crate) struct Guard {
    process: Option<Process>,
    tasks: Vec<JoinHandle<()>>,
}

impl Guard {
    pub(crate) fn new(process: Process, reader: JoinHandle<()>) -> Self {
        Self {
            process: Some(process),
            tasks: vec![reader],
        }
    }

    pub(crate) fn process_mut(&mut self) -> Option<&mut Process> {
        self.process.as_mut()
    }

    /// Hands everything to the running session; nothing is cleaned up when the guard drops after this.
    pub(crate) fn disarm(mut self, pty: Arc<Pty>) -> Result<Arc<Runtime>, DriverError> {
        let process = self.process.take().ok_or_else(lost_process)?;
        let tasks = std::mem::take(&mut self.tasks);
        Ok(Arc::new(Runtime::new(process, tasks, pty)))
    }

    /// Ends the process of a start that did not become ready and waits until it is gone.
    pub(crate) async fn end(mut self) -> Result<End, DriverError> {
        let Some(process) = self.process.take() else {
            return Err(lost_process());
        };
        let outcome = tokio::time::timeout(CLOSE_TIMEOUT, process.stop()).await;
        for mut task in std::mem::take(&mut self.tasks) {
            if tokio::time::timeout(DRAIN_WAIT, &mut task).await.is_err() {
                task.abort();
            }
        }
        close_end(outcome)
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
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    let _ = tokio::time::timeout(CLOSE_TIMEOUT, process.stop()).await;
                    for task in tasks {
                        task.abort();
                    }
                });
            }
            Err(_) => {
                drop(process);
                for task in tasks {
                    task.abort();
                }
            }
        }
    }
}
