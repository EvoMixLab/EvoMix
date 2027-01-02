use std::fmt;
use std::future::ready;
use std::path::PathBuf;

use evomix_protocol::Answer;
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot, watch};

use crate::attachments::Files;
use crate::attachments::disks::Disks;
use crate::conversation::{Conversation, Request};
use crate::disk::Disk;
use crate::message::Message;
use crate::server::Serve;
use crate::store::{Journal, Progress};
use crate::{
    Agent, AgentKind, AnswerError, Choices, ChooseError, Event, MessageId, Program, SendError,
    SessionEvent, SessionId, Setup, Store, StoreError,
};

/// What runs the agent of a session: a program of its own, or a server in this process.
pub(crate) enum Start {
    Program(Command),
    Server(Serve),
}

/// A session that is about to begin, with its first message.
#[derive(Clone)]
pub struct NewSession {
    pub id: SessionId,
    pub agent: AgentKind,
    pub folder: PathBuf,
    pub choices: Choices,
    /// The identifier of the message.
    pub message: MessageId,
    pub text: String,
    /// The identifiers of what was attached to it.
    pub attachments: Vec<String>,
}

/// The messages that an agent does not know, the oldest first, and where their files are.
pub(crate) struct Unread {
    pub messages: Vec<(u64, Message)>,
    pub files: Files,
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
    /// `unread`, the oldest first. `checks` are the threads of the host that wait for disks.
    pub(crate) fn run<A: Agent>(
        agent: A,
        setup: &Setup,
        start: impl Future<Output = Result<Start, String>> + Send + 'static,
        journal: Journal,
        unread: Unread,
        checks: Disks,
    ) -> Self {
        let (requests, queue) = mpsc::unbounded_channel();
        let run = Self {
            id: journal.session().clone(),
            store: journal.store().clone(),
            requests,
            progress: journal.progress(),
        };
        let disk = Disk::new(setup.folder.clone(), checks);
        let conversation = Conversation::new(agent, setup, journal, unread, disk);
        tokio::spawn(conversation.run(start, queue));
        run
    }

    /// Stores a new session, and runs an agent in it. With `resume`, the agent goes on with an earlier
    /// session of its own. This is for tests with agents of their own, and takes no attachments. `Host`
    /// also asks whether the agent may work in the folder.
    pub async fn start<A: Agent>(
        agent: A,
        program: &Program,
        new: &NewSession,
        resume: Option<&str>,
        store: &Store,
    ) -> Result<Self, SendError> {
        let setup = Setup {
            folder: new.folder.clone(),
            resume: resume.map(ToOwned::to_owned),
            choices: new.choices.clone(),
        };
        let mut command = program.command();
        command
            .args(agent.arguments(&setup))
            .current_dir(&setup.folder);
        let journal = Journal::create(store, new, Vec::new()).await?;
        let first = Message {
            id: new.message.clone(),
            text: new.text.clone(),
            attachments: Vec::new(),
        };
        let unread = Unread {
            messages: vec![(journal.number(), first)],
            files: Files::new(setup.folder.as_path().into(), [].into()),
        };
        let start = ready(Ok(Start::Program(command)));
        Ok(Self::run(
            agent,
            &setup,
            start,
            journal,
            unread,
            Disks::new(),
        ))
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
        let (text, attachments) = (text.to_owned(), Vec::new());
        self.deliver(Message {
            id,
            text,
            attachments,
        })
        .await
    }

    /// Like [`Self::send`], for a message with attachments.
    pub(crate) async fn deliver(&self, message: Message) -> Result<Option<u64>, SendError> {
        let (answer, number) = oneshot::channel();
        let request = Request::Send {
            message: message.clone(),
            answer,
        };
        if self.requests.send(request).is_ok()
            && let Ok(number) = number.await
        {
            return number.map(Some);
        }
        // The run is over, but the session still knows what it has accepted.
        let stored = self.store.message(&self.id, &message.id).await?;
        let number = |stored| number_of(stored, &message.text, &message.names());
        stored.map(number).transpose()
    }

    /// Keeps what a person has chosen for the next message. Returns nothing when this run is over, and
    /// then nothing is stored.
    pub(crate) async fn choose(&self, choices: Choices) -> Option<Result<(), ChooseError>> {
        let (answer, chosen) = oneshot::channel();
        let request = Request::Choose { choices, answer };
        self.requests.send(request).ok()?;
        chosen.await.ok()
    }

    /// Returns after the last event.
    pub async fn stop(&self) {
        let _ = self.requests.send(Request::Stop);
        let _ = self.ended().await;
    }

    /// Answers a request of this run, and returns once the answer is stored. Fails when the request is
    /// settled, or when the answer does not fit it.
    pub(crate) async fn answer(&self, number: u64, answer: Answer) -> Result<(), AnswerError> {
        let (reply, taken) = oneshot::channel();
        let request = Request::Answer {
            number,
            answer,
            reply,
        };
        if self.requests.send(request).is_err() {
            return Err(AnswerError::Settled);
        }
        // A conversation that ends without a reply has settled the request as well.
        taken.await.unwrap_or(Err(AnswerError::Settled))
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

/// The number of a stored message, if it is the one that is being sent with these attachments.
pub(crate) fn number_of(
    stored: SessionEvent,
    text: &str,
    attachments: &[String],
) -> Result<u64, SendError> {
    match stored.event {
        Event::Message {
            text: known,
            attachments: attached,
            ..
        } if known == text && attached.iter().map(|it| &it.id).eq(attachments) => Ok(stored.number),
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
