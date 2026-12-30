//! Following the session's transcript file and feeding what it gains to the session.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::claude_pty::transcript::Transcript;

use crate::claude_code::state::Shared;
use crate::claude_code::tail::Follower;

/// How many catch-up requests may wait for the tailer.
const QUEUE: usize = 4;

/// Asks the tailer to read what the transcript file holds now.
#[derive(Clone)]
pub(crate) struct Tailer {
    commands: mpsc::Sender<Command>,
}

enum Command {
    CatchUp(oneshot::Sender<()>),
}

impl Tailer {
    /// Starts following `path` from `offset` bytes on, where `inode` is the file that held those
    /// bytes when the offset was taken, or `None` when there was no file yet, with `reader` as
    /// what it has taken so far.
    pub(crate) fn start(
        path: PathBuf,
        offset: u64,
        inode: Option<u64>,
        shared: Arc<Shared>,
        reader: Transcript,
    ) -> (Self, JoinHandle<()>) {
        let (commands, receiver) = mpsc::channel(QUEUE);
        let task = tokio::spawn(run(path, offset, inode, shared, receiver, reader));
        (Self { commands }, task)
    }

    /// Waits until the tailer has read everything the file holds now.
    pub(crate) async fn catch_up(&self) {
        let (done, wait) = oneshot::channel();
        if self.commands.send(Command::CatchUp(done)).await.is_ok() {
            let _ = wait.await;
        }
    }
}

async fn run(
    path: PathBuf,
    offset: u64,
    inode: Option<u64>,
    shared: Arc<Shared>,
    mut commands: mpsc::Receiver<Command>,
    mut transcript: Transcript,
) {
    let mut follower = match Follower::new(&path, offset, inode).await {
        Ok(follower) => follower,
        Err(error) => {
            tracing::warn!(%error, "the transcript could not be followed");
            shared.transcript_unreadable(&error.to_string()).await;
            return;
        }
    };
    loop {
        tokio::select! {
            lines = follower.next_lines() => match lines {
                Ok(lines) => take_lines(&mut transcript, &lines, &shared).await,
                Err(error) => {
                    tracing::warn!(%error, "the transcript could not be read");
                    shared.transcript_unreadable(&error.to_string()).await;
                    break;
                }
            },
            command = commands.recv() => match command {
                Some(Command::CatchUp(done)) => {
                    catch_up(&mut follower, &mut transcript, &shared).await;
                    let _ = done.send(());
                }
                None => break,
            }
        }
    }
}

async fn catch_up(follower: &mut Follower, transcript: &mut Transcript, shared: &Shared) {
    match follower.drain().await {
        Ok(lines) => take_lines(transcript, &lines, shared).await,
        Err(error) => {
            tracing::warn!(%error, "the transcript could not be read");
            shared.transcript_unreadable(&error.to_string()).await;
        }
    }
}

async fn take_lines(transcript: &mut Transcript, lines: &[Vec<u8>], shared: &Shared) {
    for line in lines {
        match transcript.take(line) {
            Ok(Some(record)) => shared.on_record(record).await,
            Ok(None) => {}
            Err(unreadable) => {
                tracing::warn!(?unreadable, "a transcript line could not be read");
                shared.unreadable_line().await;
            }
        }
    }
}
