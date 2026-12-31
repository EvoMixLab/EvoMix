//! Following the session's transcript file and feeding what it gains to the session.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::claude_pty::transcript::Transcript;

use crate::claude_code::state::Shared;
use crate::claude_code::tail::Follower;

/// How many catch-up requests may wait for the tailer.
const QUEUE: usize = 4;

/// How long to wait before looking again for a transcript folder Claude Code has not made yet;
/// no timer of the driver looks again faster than once a second.
const FOLDER_WAIT: Duration = Duration::from_secs(1);

/// Asks the tailer to read what the transcript file holds now.
#[derive(Clone)]
pub(crate) struct Tailer {
    commands: mpsc::Sender<Command>,
}

enum Command {
    CatchUp(oneshot::Sender<()>),
}

impl Tailer {
    /// Starts following a new session's transcript at `path`, which Claude Code may not have
    /// made yet, with `reader` as what it has taken so far.
    pub(crate) fn start_new(
        path: PathBuf,
        shared: Arc<Shared>,
        reader: Transcript,
    ) -> (Self, JoinHandle<()>) {
        let (commands, receiver) = mpsc::channel(QUEUE);
        let task = tokio::spawn(run(Following::New { path }, shared, receiver, reader));
        (Self { commands }, task)
    }

    /// Starts following a conversation that exists already, whose `follower` is open, with
    /// `reader` as what it has taken so far.
    pub(crate) fn start_following(
        follower: Follower,
        shared: Arc<Shared>,
        reader: Transcript,
    ) -> (Self, JoinHandle<()>) {
        let (commands, receiver) = mpsc::channel(QUEUE);
        let task = tokio::spawn(run(
            Following::Open(Box::new(follower)),
            shared,
            receiver,
            reader,
        ));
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

/// What the tailer starts from: a transcript Claude Code may not have made yet, or an open
/// follower.
enum Following {
    New { path: PathBuf },
    Open(Box<Follower>),
}

async fn run(
    beginning: Following,
    shared: Arc<Shared>,
    mut commands: mpsc::Receiver<Command>,
    mut transcript: Transcript,
) {
    let mut follower = match beginning {
        Following::Open(follower) => *follower,
        Following::New { path } => match follow(&path, &mut commands, &shared).await {
            Some(follower) => follower,
            None => return,
        },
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

/// Starts following a new session's transcript. A folder Claude Code has not made yet is waited
/// for, since Claude Code makes it with the first row; catch-up requests are answered meanwhile.
async fn follow(
    path: &Path,
    commands: &mut mpsc::Receiver<Command>,
    shared: &Shared,
) -> Option<Follower> {
    loop {
        match Follower::new(path, 0, None).await {
            Ok(follower) => return Some(follower),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                tokio::select! {
                    () = tokio::time::sleep(FOLDER_WAIT) => {}
                    command = commands.recv() => match command {
                        Some(Command::CatchUp(done)) => {
                            let _ = done.send(());
                        }
                        None => return None,
                    },
                }
            }
            Err(error) => {
                tracing::warn!(%error, "the transcript could not be followed");
                shared.transcript_unreadable(&error.to_string()).await;
                return None;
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

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::{SessionId, SessionUpdate};

    use super::*;
    use crate::acp::driver::{BoxFuture, DriverError};
    use crate::acp::outgoing::{Notice, UpdateSender, UpdateSink};
    use crate::acp::tools::ToolHandle;
    use crate::acp::turn::TurnEndSignal;
    use crate::claude_code::state::Shared;
    use crate::claude_code::turn::TurnEnd;
    use crate::claude_code::writer::Writer;
    use crate::pty::Pty;

    struct AcceptingSink;

    impl UpdateSink for AcceptingSink {
        fn send_update(&self, _update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
            Box::pin(async { Ok(()) })
        }

        fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
            Box::pin(async { Ok(()) })
        }

        fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn shared_for(
        path: &Path,
    ) -> Result<(Arc<Shared>, std::os::fd::OwnedFd), Box<dyn std::error::Error>> {
        let updates = UpdateSender::new(AcceptingSink);
        let (pty, slave) = Pty::open(50, 200)?;
        let (writer, _writer_task) = Writer::start(Arc::new(pty));
        let tools = ToolHandle::new(
            SessionId::new("test"),
            updates.clone(),
            Duration::from_secs(1),
        );
        let shared = Arc::new(Shared::new(updates, tools, writer, path.to_path_buf()));
        Ok((shared, slave))
    }

    #[tokio::test]
    async fn a_transcript_folder_that_is_not_there_yet_is_waited_for()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("projects").join("demo");
        let path = folder.join("session.jsonl");
        let (shared, _slave) = shared_for(&path)?;
        let (tailer, _task) =
            Tailer::start_new(path.clone(), shared.clone(), Transcript::default());
        shared.attach_tailer(tailer);
        let mut turn = shared.turns().begin()?;
        shared.begin_turn().await;

        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            shared.fault().is_none(),
            "a folder not made yet is no fault"
        );

        std::fs::create_dir_all(&folder)?;
        let rows = [
            r#"{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"Hello"}}"#,
            r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","message":{"id":"msg_1","model":"claude-test","content":[{"type":"text","text":"Hi."}]}}"#,
            r#"{"type":"system","subtype":"turn_duration","uuid":"e1","parentUuid":"a1","durationMs":5}"#,
        ];
        std::fs::write(&path, format!("{}\n", rows.join("\n")))?;
        shared
            .on_hook_end(
                Some("prompt-1".to_owned()),
                TurnEndSignal::Stop {
                    last_assistant_message: None,
                },
            )
            .await;

        let end = tokio::time::timeout(Duration::from_secs(5), turn.wait()).await?;
        assert!(
            matches!(end, TurnEnd::Signal { .. }),
            "the turn ends at its last row"
        );
        Ok(())
    }
}
