//! Starting Claude Code on a terminal: what owns it until it is ready, and what the terminal showed.

use std::sync::{Arc, Mutex, PoisonError};

use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::acp::driver::DriverError;
use crate::claude_code::runtime::Runtime;
use crate::claude_code::state::Shared;
use crate::claude_code::status::{self, Status};
use crate::process::Process;
use crate::pty::Pty;

/// The last bytes the terminal showed, kept to say what went wrong when Claude Code ends early.
const OUTPUT_TAIL: usize = 8 * 1024;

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

/// Drains the terminal, so that Claude Code never waits on a full terminal, and keeps the last
/// bytes. It answers the status protocol's question until Claude Code first reports `state=idle`
/// (the watch turns true then), so that before ready only the reader writes to the terminal and
/// after it only the writer. Every `state=done` report goes to `done`.
pub(crate) fn spawn_reader(
    pty: Arc<Pty>,
    output: Arc<Mutex<OutputTail>>,
    done: mpsc::UnboundedSender<()>,
) -> (JoinHandle<()>, watch::Receiver<bool>) {
    let (idle, idle_rx) = watch::channel(false);
    let task = tokio::spawn(async move {
        let mut status = Status::new();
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
                    if fed.answer
                        && let Err(error) = pty.write_all(status::ANSWER).await
                    {
                        tracing::debug!(%error, "the answer to Claude Code's status question did not go out");
                    }
                    if fed.idle_now {
                        let _ = idle.send(true);
                    }
                    if fed.done {
                        let _ = done.send(());
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "reading Claude Code's terminal ended");
                    break;
                }
            }
        }
    });
    (task, idle_rx)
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

/// What a ready session hands its runtime: its terminal, its shared state and the tasks that serve it.
pub(crate) struct Running {
    pub(crate) pty: Arc<Pty>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) output: Arc<Mutex<OutputTail>>,
    pub(crate) tasks: Vec<JoinHandle<()>>,
    pub(crate) hook_task: JoinHandle<()>,
}

/// Owns the process and its reader while a start waits; ends them when dropped before it is ready.
pub(crate) struct Guard {
    process: Option<Process>,
    stop: Option<OwnedWriteHalf>,
    tasks: Vec<JoinHandle<()>>,
}

impl Guard {
    pub(crate) fn new(process: Process, stop: OwnedWriteHalf, reader: JoinHandle<()>) -> Self {
        Self {
            process: Some(process),
            stop: Some(stop),
            tasks: vec![reader],
        }
    }

    pub(crate) fn process_mut(&mut self) -> Option<&mut Process> {
        self.process.as_mut()
    }

    /// Hands everything to the running session; nothing is cleaned up when the guard drops after this.
    pub(crate) fn disarm(mut self, mut running: Running) -> Result<Arc<Runtime>, DriverError> {
        let process = self.process.take().ok_or_else(lost_process)?;
        let stop = self.stop.take();
        let mut tasks = std::mem::take(&mut self.tasks);
        tasks.append(&mut running.tasks);
        Ok(Arc::new(Runtime::new(process, stop, running, tasks)))
    }

    /// Takes the process of a start whose process has ended; the caller ends it and reaps it.
    pub(crate) fn take_ended(&mut self) -> Option<Process> {
        drop(self.stop.take());
        self.process.take()
    }

    pub(crate) fn abort_tasks(&mut self) {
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
