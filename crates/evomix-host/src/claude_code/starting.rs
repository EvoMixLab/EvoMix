//! A Claude Code start that is not ready yet: the process, its terminal and what it showed.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

use crate::acp::driver::{DriverError, SessionSpec};
use crate::acp::hook_types::HookEventStream;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_code::cancel::Canceller;
use crate::claude_code::failure;
use crate::claude_code::hooks;
use crate::claude_code::launch::{self, Guard, OutputTail};
use crate::claude_code::ready::{self, Startup};
use crate::claude_code::session::{ClaudeSession, Start};
use crate::claude_code::state::{self, Shared};
use crate::claude_code::status::{Signs, TurnReport};
use crate::claude_code::transcript::Tailer;
use crate::claude_code::writer::Writer;
use crate::claude_pty::history as transcript_history;
use crate::claude_pty::history::History;
use crate::claude_pty::transcript::{Record, Transcript};
use crate::process::Process;
use crate::pty::Pty;

/// The terminal size Claude Code starts with: large enough that its screen wraps little.
const ROWS: u16 = 50;
const COLS: u16 = 200;

/// What Claude Code prints when it has no conversation with the id it was told to resume.
const NO_CONVERSATION: &str = "No conversation found";

fn record_error(path: &Path, error: &std::io::Error) -> DriverError {
    failure(
        "startup_failed",
        format!(
            "EvoMix could not read Claude Code's transcript at {}: {error}",
            path.display()
        ),
    )
}

fn missing_record(path: &Path) -> DriverError {
    failure(
        "startup_failed",
        format!(
            "EvoMix could not read Claude Code's transcript at {}: the file is missing",
            path.display()
        ),
    )
}

/// Reads the history out of the transcript file, or out of its first `len` bytes when `len` is
/// given, on a blocking thread: a long conversation is many megabytes. Returns the inode of the
/// file it read. The reader it returns has taken those lines, so the live tailer goes on after
/// them.
async fn read_history(path: &Path, len: Option<u64>) -> Result<(History, u64), DriverError> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|error| record_error(path, &error))?;
    let inode = file
        .metadata()
        .await
        .map_err(|error| record_error(path, &error))?
        .ino();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .await
        .map_err(|error| record_error(path, &error))?;
    let history = tokio::task::spawn_blocking(move || {
        let bytes = match len {
            Some(len) => {
                let len = usize::try_from(len).unwrap_or(usize::MAX).min(bytes.len());
                &bytes[..len]
            }
            None => &bytes[..],
        };
        transcript_history::read(bytes)
    })
    .await
    .map_err(|error| {
        failure(
            "startup_failed",
            format!("EvoMix could not read Claude Code's transcript: {error}"),
        )
    })?;
    Ok((history, inode))
}

/// What a start owns until Claude Code is ready: the process, its terminal and what it showed.
pub(crate) struct Starting {
    guard: Guard,
    pty: Arc<Pty>,
    output: Arc<Mutex<OutputTail>>,
    signs: watch::Receiver<Signs>,
    hook_events: HookEventStream,
    reports_receiver: mpsc::UnboundedReceiver<TurnReport>,
    updates: UpdateSender,
    tools: ToolHandle,
    accept_timeout: Duration,
    hooks_timeout: Duration,
    cancel_fallback: Duration,
}

impl Starting {
    /// Waits until Claude Code can take a message.
    pub(crate) async fn wait(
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

    /// Starts `claude` on a terminal and takes from `spec` what the running session needs.
    pub(crate) async fn spawn(
        command: &Command,
        spec: SessionSpec,
        accept_timeout: Duration,
        hooks_timeout: Duration,
        cancel_fallback: Duration,
    ) -> Result<Self, DriverError> {
        let (process, terminal) =
            Process::start_terminal(command, ROWS, COLS)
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
        Ok(Self {
            guard: Guard::new(process, reader),
            pty,
            output,
            signs,
            hook_events: spec.hook_events,
            reports_receiver,
            updates: spec.updates.clone(),
            tools: spec.tools.clone(),
            accept_timeout,
            hooks_timeout,
            cancel_fallback,
        })
    }

    /// Hands the ready process and its terminal to a running session. A conversation that
    /// exists already is read from its record first, so that its tailer goes on after what the
    /// history shows and nothing is shown twice. A resumed conversation's tailer skips what the
    /// file held when Claude Code started.
    pub(crate) async fn begin(
        self,
        transcript_path: String,
        transcript_len: Option<u64>,
        transcript_ino: Option<u64>,
        start: Start,
    ) -> Result<(ClaudeSession, Vec<Record>), DriverError> {
        let transcript_path = PathBuf::from(transcript_path);
        let (offset, inode, reader, records, unreadable) = match start {
            Start::New => (0, None, Transcript::default(), Vec::new(), 0),
            Start::Resume => {
                let len = transcript_len.ok_or_else(|| missing_record(&transcript_path))?;
                let inode = transcript_ino.ok_or_else(|| missing_record(&transcript_path))?;
                let (history, _) = read_history(&transcript_path, Some(len)).await?;
                (history.offset, Some(inode), history.reader, Vec::new(), 0)
            }
            Start::Load => {
                let (history, inode) = read_history(&transcript_path, None).await?;
                (
                    history.offset,
                    Some(inode),
                    history.reader,
                    history.records,
                    history.unreadable,
                )
            }
        };
        let session = self.run(transcript_path, offset, inode, reader)?;
        if unreadable > 0 {
            session.shared.loaded_unreadable(unreadable);
        }
        Ok((session, records))
    }

    /// Hands the ready process and its terminal to a running session whose tailer reads the
    /// transcript from `offset` on, where `inode` is the file that held those bytes or `None`
    /// when there was no file yet, with `reader` as what it has taken so far.
    pub(crate) fn run(
        self,
        transcript_path: PathBuf,
        offset: u64,
        inode: Option<u64>,
        reader: Transcript,
    ) -> Result<ClaudeSession, DriverError> {
        let (writer, writer_task) = Writer::start(self.pty.clone());
        let shared = Arc::new(Shared::new(
            self.updates,
            self.tools,
            writer,
            transcript_path.clone(),
        ));
        let (tailer, tailer_task) =
            Tailer::start(transcript_path, offset, inode, shared.clone(), reader);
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
        let canceller = Canceller::new(shared.clone(), runtime.clone(), self.cancel_fallback);
        Ok(ClaudeSession {
            runtime,
            shared,
            accept_timeout: self.accept_timeout,
            hooks_timeout: self.hooks_timeout,
            canceller,
        })
    }

    /// Ends a start whose process ended before it was ready and returns the error to report.
    /// A resume of a conversation Claude Code does not have is a session not found.
    pub(crate) async fn exited(self, start: Start, session_id: &str) -> DriverError {
        let ended = self.guard.end().await;
        let output = launch::text_of(&self.output);
        if start != Start::New && output.contains(NO_CONVERSATION) {
            return DriverError::session_not_found(format!(
                "Claude Code has no conversation with session ID {session_id}."
            ));
        }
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
    pub(crate) async fn not_ready(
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
