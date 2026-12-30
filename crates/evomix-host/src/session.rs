use std::path::{Path, PathBuf};
use std::{fmt, io};

use tokio::sync::{mpsc, oneshot, watch};

use crate::conversation::{Conversation, Request};
use crate::process::{Process, Streams};
use crate::store::{Journal, Progress};
use crate::{
    Agent, AgentKind, Event, MessageId, Program, SessionEvent, SessionId, Setup, Store, StoreError,
};

/// A session that is about to begin, with its first message.
#[derive(Clone)]
pub struct NewSession {
    pub id: SessionId,
    pub agent: AgentKind,
    pub folder: PathBuf,
    /// Without one, the agent's own configuration decides.
    pub model: Option<String>,
    /// The identifier of the message.
    pub message: MessageId,
    pub text: String,
}

/// A running agent. It stops when somebody stops it, when it cannot go on, or when nobody holds its
/// session any more.
#[derive(Clone)]
pub struct Session {
    id: SessionId,
    store: Store,
    requests: mpsc::UnboundedSender<Request>,
    progress: watch::Receiver<Progress>,
}

impl Session {
    /// Starts an agent in the current tokio runtime, and then stores its session with the first
    /// message. With `resume`, the agent goes on with an earlier session of its own.
    pub async fn start<A: Agent>(
        agent: A,
        program: &Program,
        new: &NewSession,
        resume: Option<&str>,
        store: &Store,
    ) -> Result<Self, StartError> {
        let mut new = new.clone();
        new.folder = absolute_folder(&new.folder).await?;
        let setup = Setup {
            folder: new.folder.clone(),
            resume: resume.map(ToOwned::to_owned),
            model: new.model.clone(),
        };
        let launched = launch(&agent, program, &setup).await?;
        // On a task of its own, so that a caller that stops waiting neither keeps the database from
        // the others nor leaves a session that nothing runs.
        let run = record_and_run(agent, setup, new, launched, store.clone());
        store.on_own_task(run).await.map_err(StartError::Store)?
    }

    /// The name of this session in the store.
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// Stores a message, and returns its number. The agent gets the message as soon as it can take
    /// one, if it has not ended by then.
    ///
    /// Sending an identifier again returns the same number, and the agent does not get the message
    /// again.
    pub async fn send(&self, id: MessageId, text: &str) -> Result<u64, SendError> {
        let (answer, number) = oneshot::channel();
        let request = Request::Send {
            id: id.clone(),
            text: text.to_owned(),
            answer,
        };
        if self.requests.send(request).is_ok()
            && let Ok(number) = number.await
        {
            return number;
        }
        // The session is over, but it still knows what it has accepted.
        let stored = self.store.message(&self.id, &id).await;
        match stored.map_err(SendError::Store)? {
            Some(stored) => number_of(stored, text),
            None => Err(SendError::Over),
        }
    }

    /// Returns after the last event.
    pub async fn stop(&self) {
        let _ = self.requests.send(Request::Stop);
        let mut progress = self.progress.clone();
        let _ = progress.wait_for(|progress| progress.end.is_some()).await;
    }

    /// Waits for events with a higher number than this, and returns at most 1,000 of them. There are
    /// none after the last event. When storing has failed, the stored events come first, and then the
    /// reason.
    pub async fn events_after(&self, number: u64) -> Result<Vec<SessionEvent>, StoreError> {
        let mut progress = self.progress.clone();
        let _ = progress
            .wait_for(|progress| progress.number > number || progress.end.is_some())
            .await;
        let events = self.store.events_after(&self.id, number).await?;
        match &progress.borrow().end {
            Some(Err(failure)) if events.is_empty() => Err(failure.clone()),
            _ => Ok(events),
        }
    }
}

/// Records the session of a launched agent, and runs it from then on.
async fn record_and_run<A: Agent>(
    agent: A,
    setup: Setup,
    new: NewSession,
    (process, streams): (Process, Streams),
    store: Store,
) -> Result<Session, StartError> {
    let journal = match Journal::create(&store, &new).await {
        Ok(journal) => journal,
        Err(failure) => {
            // Without its input the agent has to go, and `stop` waits for that.
            drop(streams);
            let _ = process.stop().await;
            return Err(StartError::Store(failure));
        }
    };
    let progress = journal.progress();
    let first = (progress.borrow().number, new.text);
    let (requests, request_queue) = mpsc::unbounded_channel();
    let conversation = Conversation::new(agent, &setup, journal, vec![first]);
    tokio::spawn(conversation.run(process, streams, request_queue));
    Ok(Session {
        id: new.id,
        store,
        requests,
        progress,
    })
}

/// Starts the agent's program.
async fn launch<A: Agent>(
    agent: &A,
    program: &Program,
    setup: &Setup,
) -> Result<(Process, Streams), StartError> {
    let mut command = program.command();
    command
        .args(agent.arguments(setup))
        .current_dir(&setup.folder);
    Process::start(&command).await.map_err(|reason| {
        let path = program.path.clone();
        StartError::Program { path, reason }
    })
}

/// The absolute path of a folder that can be opened.
async fn absolute_folder(folder: &Path) -> Result<PathBuf, StartError> {
    let failed = |reason| StartError::Folder {
        path: folder.to_owned(),
        reason,
    };
    // The system would report a wrong folder as if the program was missing.
    let listing = tokio::fs::read_dir(folder).await;
    listing.map(drop).map_err(failed)?;
    std::path::absolute(folder).map_err(failed)
}

/// The number of a stored message, if it is the one that is being sent.
pub(crate) fn number_of(stored: SessionEvent, text: &str) -> Result<u64, SendError> {
    match stored.event {
        Event::Message { text: known, .. } if known == text => Ok(stored.number),
        _ => Err(SendError::Reused {
            number: stored.number,
        }),
    }
}

/// Leaves out what was said, because it can hold secrets.
impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let events = self.progress.borrow().number;
        let mut session = formatter.debug_struct("Session");
        session.field("events", &events).finish_non_exhaustive()
    }
}

/// Why an agent cannot start.
#[derive(Debug)]
pub enum StartError {
    /// The folder that it should work in cannot be opened.
    Folder {
        path: PathBuf,
        reason: io::Error,
    },
    Program {
        path: PathBuf,
        reason: io::Error,
    },
    /// The session cannot be recorded.
    Store(StoreError),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (action, path, reason) = match self {
            Self::Folder { path, reason } => ("open the folder", path, reason),
            Self::Program { path, reason } => ("start", path, reason),
            Self::Store(failure) => return failure.fmt(formatter),
        };
        write!(formatter, "cannot {action} {}: {reason}", path.display())
    }
}

impl std::error::Error for StartError {}

/// Why a message was not accepted.
#[derive(Debug)]
pub enum SendError {
    /// The session is over, so the message is not stored and nobody reads it.
    Over,
    /// The identifier already names another message, which has this number.
    Reused {
        number: u64,
    },
    Store(StoreError),
}

impl fmt::Display for SendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Over => formatter.write_str("the session is over"),
            Self::Reused { number } => {
                write!(formatter, "message {number} already has this identifier")
            }
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for SendError {}
