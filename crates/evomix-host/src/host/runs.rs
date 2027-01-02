use std::collections::HashMap;
use std::path::{Path, PathBuf, absolute};
use std::sync::Arc;

use evomix_protocol::Answer;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use super::launch::{Launch, cannot_open, longest_text};
use super::trust::real_folder;
use super::{AnswerError, Host, SendError, StartError};
use crate::message::{Draft, Load, Message};
use crate::session::number_of;
use crate::store::Journal;
use crate::{AgentKind, Event, MessageId, NewSession, Session, SessionId};

/// The latest agent of a session. Only the holder of the lock starts another one.
type Run = Arc<Mutex<Option<Session>>>;

/// The runs of all sessions that had one since the host was opened. Clones share them.
#[derive(Clone, Default)]
pub(super) struct Runs(Arc<Mutex<HashMap<SessionId, Run>>>);

impl Runs {
    async fn of(&self, session: &SessionId) -> Run {
        let mut runs = self.0.lock().await;
        runs.entry(session.clone()).or_default().clone()
    }
}

impl Host {
    /// Stores the session with its first message, and then starts the agent on a task of its own.
    /// Called again with the same session, it does nothing.
    pub async fn start(&self, new: NewSession) -> Result<(), StartError> {
        let host = self.clone();
        // On a task of its own, so that a caller that stops waiting does not leave a session that is
        // stored as running and that nothing runs.
        let work = async move { host.start_now(new).await };
        self.store.on_own_task(work).await?
    }

    async fn start_now(&self, mut new: NewSession) -> Result<(), StartError> {
        let run = self.runs.of(&new.id).await;
        let mut run = run.lock().await;
        if let Some(known) = self.store.event(&new.id, 1).await? {
            let is_first = matches!(&known.event, Event::Message { id, .. } if *id == new.message);
            let is_same = is_first && number_of(known, &new.text, &new.attachments).is_ok();
            return is_same.then_some(()).ok_or(StartError::Reused);
        }
        let first = Draft {
            id: new.message.clone(),
            text: new.text.clone(),
            attachments: new.attachments.clone(),
        };
        let first = self.checked(&new.id, new.agent, first).await?;
        let folder = real_folder(&new.folder).await;
        let folders = folder.and_then(|real| Ok((real, absolute(&new.folder)?)));
        let (real, folder) = folders.map_err(|reason| StartError::Folder {
            path: new.folder,
            reason,
        })?;
        if let Some(asked) = self.question(&real).await? {
            return Err(StartError::NotTrusted(asked));
        }
        new.folder = folder;
        let journal = Journal::create(&self.store, &new, first.attachments.clone()).await?;
        *run = Some(self.launch(Launch {
            agent: new.agent,
            folder: Ok(real),
            model: new.model,
            edits_were_allowed: false,
            journal,
            waiting: vec![(1, first)],
        }));
        Ok(())
    }

    /// Stores a message, and starts the agent if it is not running. Returns the number of the message.
    /// Called again with the same message, it returns the same number and does nothing.
    pub async fn send(
        &self,
        session: &SessionId,
        id: MessageId,
        text: &str,
        attachments: &[String],
    ) -> Result<u64, SendError> {
        let (host, session) = (self.clone(), session.clone());
        let draft = Draft {
            id,
            text: text.to_owned(),
            attachments: attachments.to_vec(),
        };
        // On a task of its own, as in `start`.
        let work = async move { host.send_now(&session, draft).await };
        self.store.on_own_task(work).await?
    }

    async fn send_now(&self, session: &SessionId, draft: Draft) -> Result<u64, SendError> {
        let run = self.runs.of(session).await;
        let mut run = run.lock().await;
        if let Some(known) = self.store.message(session, &draft.id).await? {
            return number_of(known, &draft.text, &draft.attachments);
        }
        let agent = self.store.session(session).await?.agent;
        let message = self.checked(session, agent, draft).await?;
        let mut failure = None;
        if let Some(run) = &*run {
            if let Some(number) = run.deliver(message.clone()).await? {
                return Ok(number);
            }
            // The old agent has to be gone before another one starts.
            failure = run.ended().await.err();
        }
        // Only now, because the last events of that run can have changed it.
        let stored = self.store.session(session).await?;
        let folder = self.folder_of(&stored.folder).await?;
        let model = stored.model.clone();
        let edits_were_allowed = self.store.has_allowed_edits(session).await?;
        let (journal, waiting) = Journal::go_on(&self.store, stored, failure, message).await?;
        let number = journal.number();
        *run = Some(self.launch(Launch {
            agent,
            folder,
            model,
            edits_were_allowed,
            journal,
            waiting,
        }));
        Ok(number)
    }

    /// Finds what is attached to a message. Fails if it is too much for the agent, or if not all of it
    /// is there. This takes two seconds at most, in which nothing else can be sent in this session.
    async fn checked(
        &self,
        session: &SessionId,
        agent: AgentKind,
        draft: Draft,
    ) -> Result<Message, SendError> {
        let attachments = self.store.attachments_for(session, &draft.attachments);
        let message = Message {
            id: draft.id,
            text: draft.text,
            attachments: attachments.await?,
        };
        let files = self.attachments.files();
        Load::of(&message, files).check(longest_text(agent))?;
        files.are_there(&message.attachments).await?;
        Ok(message)
    }

    /// Where the agent of a stored session has to start. If the folder cannot be opened, the message
    /// is stored all the same, and the run tells the reason.
    async fn folder_of(&self, stored: &Path) -> Result<Result<PathBuf, String>, SendError> {
        let real = match real_folder(stored).await {
            Ok(real) => real,
            Err(reason) => return Ok(Err(cannot_open(stored, &reason))),
        };
        match self.question(&real).await? {
            Some(asked) => Err(SendError::NotTrusted(asked)),
            None => Ok(Ok(real)),
        }
    }

    /// Answers a request of a session, and returns once the answer is stored. Like a message, the answer
    /// goes on a task of its own, so that it is stored even when the caller stops waiting.
    pub async fn answer(
        &self,
        session: &SessionId,
        request: u64,
        answer: Answer,
    ) -> Result<(), AnswerError> {
        let (host, session) = (self.clone(), session.clone());
        let work = async move { host.answer_now(&session, request, answer).await };
        self.store
            .on_own_task(work)
            .await
            .map_err(AnswerError::Store)?
    }

    async fn answer_now(
        &self,
        session: &SessionId,
        request: u64,
        answer: Answer,
    ) -> Result<(), AnswerError> {
        let run = self.runs.of(session).await;
        let run = run.lock().await;
        match &*run {
            Some(run) => run.answer(request, answer).await,
            None => Err(AnswerError::Settled),
        }
    }

    /// Stops the agent of a session, and returns after its last event. Does nothing when none runs.
    pub async fn stop(&self, session: &SessionId) {
        let run = self.runs.of(session).await;
        if let Some(run) = &*run.lock().await {
            run.stop().await;
        }
    }

    /// Stops all agents, and closes the database, also for all clones. Another host can open it then.
    pub async fn close(&self) {
        let runs = self.runs.0.lock().await;
        let mut stopping = JoinSet::new();
        for run in runs.values().cloned() {
            stopping.spawn(async move {
                let run = run.lock_owned().await;
                if let Some(run) = &*run {
                    run.stop().await;
                }
                run
            });
        }
        // Until the database is closed, these locks keep every agent from starting again.
        let _locks = stopping.join_all().await;
        self.store.close().await;
    }
}
