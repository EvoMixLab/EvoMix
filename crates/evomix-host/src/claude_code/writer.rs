//! The one writer of Claude Code's terminal: prompts and keys go out one at a time, in order.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::driver::DriverError;
use crate::claude_code::failure;
use crate::claude_code::text::CleanedText;
use crate::pty::Pty;

/// The start and end of a bracketed paste: Claude Code takes the text between them as one message.
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// How long Claude Code gets to take the pasted text before Enter goes out in a write of its own.
pub(crate) const PROMPT_SETTLE: Duration = Duration::from_millis(50);

/// The keys that send the pasted text: Ctrl+X Enter. In one place, because plain Enter makes a new
/// line after a trailing `\` and people can bind it to something else.
const SEND: &[u8] = b"\x18\r";

/// How many commands may wait for the writer.
const QUEUE: usize = 16;

/// One step the writer does on the terminal.
pub(crate) enum Write {
    /// These bytes in one write.
    Bytes(Vec<u8>),
    /// Wait this long.
    Wait(Duration),
}

struct Command {
    steps: Vec<Write>,
    done: oneshot::Sender<Result<(), DriverError>>,
}

/// Sends to the one task that writes to Claude Code's terminal.
#[derive(Clone)]
pub(crate) struct Writer {
    commands: mpsc::Sender<Command>,
}

impl Writer {
    /// Starts the writer task; it runs until every handle is dropped.
    pub(crate) fn start(pty: Arc<Pty>) -> (Self, JoinHandle<()>) {
        let (commands, mut receiver) = mpsc::channel::<Command>(QUEUE);
        let task = tokio::spawn(async move {
            while let Some(command) = receiver.recv().await {
                let result = run_steps(&pty, &command.steps).await;
                let _ = command.done.send(result);
            }
        });
        (Self { commands }, task)
    }

    /// Writes `text` as one paste and waits until Claude Code has taken it into its input box;
    /// the key that sends it goes out separately.
    pub(crate) async fn paste(&self, text: &CleanedText) -> Result<(), DriverError> {
        let steps = vec![Write::Bytes(paste(text)), Write::Wait(PROMPT_SETTLE)];
        self.run(steps).await
    }

    /// Writes the key that sends the pasted text, in a write of its own.
    pub(crate) async fn send_key(&self) -> Result<(), DriverError> {
        self.run(vec![Write::Bytes(SEND.to_vec())]).await
    }

    /// Runs `steps` in order, after everything sent before them; resolves when they are done.
    pub(crate) async fn run(&self, steps: Vec<Write>) -> Result<(), DriverError> {
        let wait = self.queue(steps).await?;
        wait.await.map_err(|_| closed())?
    }

    /// Queues `steps` behind everything sent before them without waiting for them. The receiver says
    /// how they ended.
    pub(crate) async fn queue(
        &self,
        steps: Vec<Write>,
    ) -> Result<oneshot::Receiver<Result<(), DriverError>>, DriverError> {
        let (done, wait) = oneshot::channel();
        self.commands
            .send(Command { steps, done })
            .await
            .map_err(|_| closed())?;
        Ok(wait)
    }
}

fn closed() -> DriverError {
    failure(
        "write_failed",
        "Claude Code's terminal is closed".to_owned(),
    )
}

fn paste(text: &CleanedText) -> Vec<u8> {
    let bytes_of_text = text.as_str().as_bytes();
    let mut bytes = Vec::with_capacity(PASTE_START.len() + bytes_of_text.len() + PASTE_END.len());
    bytes.extend_from_slice(PASTE_START);
    bytes.extend_from_slice(bytes_of_text);
    bytes.extend_from_slice(PASTE_END);
    bytes
}

async fn run_steps(pty: &Pty, steps: &[Write]) -> Result<(), DriverError> {
    for step in steps {
        match step {
            Write::Bytes(bytes) => pty.write_all(bytes).await.map_err(|error| {
                failure(
                    "write_failed",
                    format!("Claude Code's terminal did not take input: {error}"),
                )
            })?,
            Write::Wait(duration) => tokio::time::sleep(*duration).await,
        }
    }
    Ok(())
}
