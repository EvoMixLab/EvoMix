use std::fmt;
use std::future::ready;
use std::path::PathBuf;

use tokio::process::Command;
use tokio::sync::{mpsc, oneshot, watch};

use crate::conversation::{Conversation, Request};
use crate::server::Serve;
use crate::store::{Journal, Progress};
use crate::{
    Agent, AgentKind, Event, MessageId, Program, SendError, SessionEvent, SessionId, Setup, Store,
    StoreError,
};

/// What runs the agent of a session: a program of its own, or a server in this process.
pub(crate) enum Start {
    Program(Command),
    #[expect(
        dead_code,
        reason = "only tests start a server here until the host starts Claude Code on it"
    )]
    Server(Serve),
}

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

/// One run of an agent. It ends when somebody stops it, when the agent cannot go on, or when nobody
/// holds the run any more.
#[derive(Clone)]
pub struct Session {
    id: SessionId,
    store: Store,
    requests: mpsc::UnboundedSender<Request>,
    progress: watch::Receiver<Progress>,
}

impl Session {
    /// Runs an agent for a session that is stored already, and returns at once. `start` finds what
    /// runs the agent, and its error is for people to read. The agent does not know the messages in
    /// `waiting`, the oldest first.
    pub(crate) fn run<A: Agent>(
        agent: A,
        setup: &Setup,
        start: impl Future<Output = Result<Start, String>> + Send + 'static,
        journal: Journal,
        waiting: Vec<(u64, String)>,
    ) -> Self {
        let (requests, queue) = mpsc::unbounded_channel();
        let run = Self {
            id: journal.session().clone(),
            store: journal.store().clone(),
            requests,
            progress: journal.progress(),
        };
        let conversation = Conversation::new(agent, setup, journal, waiting);
        tokio::spawn(conversation.run(start, queue));
        run
    }

    /// Stores a new session, and runs an agent in it. With `resume`, the agent goes on with an earlier
    /// session of its own. This is for tests with agents of their own. `Host` also asks whether the
    /// agent may work in the folder.
    pub async fn start<A: Agent>(
        agent: A,
        program: &Program,
        new: &NewSession,
        resume: Option<&str>,
        store: &Store,
    ) -> Result<Self, StoreError> {
        let setup = Setup {
            folder: new.folder.clone(),
            resume: resume.map(ToOwned::to_owned),
            model: new.model.clone(),
        };
        let mut command = program.command();
        command
            .args(agent.arguments(&setup))
            .current_dir(&setup.folder);
        let journal = Journal::create(store, new).await?;
        let first = (journal.number(), new.text.clone());
        let start = ready(Ok(Start::Program(command)));
        Ok(Self::run(agent, &setup, start, journal, vec![first]))
    }

    /// The name of this session in the store.
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// Stores a message, and returns its number. The agent gets the message as soon as it can take
    /// one, if it has not ended by then. Returns nothing when this run takes no more messages. The
    /// message is not stored then.
    ///
    /// Sending an identifier again returns the same number, and the agent does not get the message
    /// again.
    pub async fn send(&self, id: MessageId, text: &str) -> Result<Option<u64>, SendError> {
        let (answer, number) = oneshot::channel();
        let request = Request::Send {
            id: id.clone(),
            text: text.to_owned(),
            answer,
        };
        if self.requests.send(request).is_ok()
            && let Ok(number) = number.await
        {
            return number.map(Some);
        }
        // The run is over, but the session still knows what it has accepted.
        let stored = self.store.message(&self.id, &id).await?;
        stored.map(|stored| number_of(stored, text)).transpose()
    }

    /// Returns after the last event.
    pub async fn stop(&self) {
        let _ = self.requests.send(Request::Stop);
        let _ = self.ended().await;
    }

    /// Returns after the last event, and fails if not everything could be stored.
    pub(crate) async fn ended(&self) -> Result<(), StoreError> {
        let mut progress = self.progress.clone();
        let end = progress.wait_for(|progress| progress.end.is_some()).await;
        let end = end.ok().and_then(|progress| progress.end.clone());
        end.unwrap_or(Ok(()))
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

#[cfg(test)]
mod tests;
