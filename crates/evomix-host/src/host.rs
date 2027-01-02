//! What the app talks to.

mod agents;
mod choices;
mod error;
mod launch;
mod models;
mod runs;
#[cfg(test)]
mod tests;
mod titles;
mod trust;

use std::path::Path;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::attachments::disks::Disks;
use crate::attachments::{Attachments, Uncleaned};
use crate::{
    AttachError, Attachment, Event, SessionEvent, SessionId, SessionSummary, Source, Store,
    StoreError,
};

use agents::Found;
pub use agents::{AgentReport, AgentStatus};
pub use error::{
    AnswerError, ChooseError, NotOffered, NotTrusted, RenameError, SendError, StartError,
    TrustError,
};
pub use models::{Model, ModelsError};
use runs::Runs;

/// The sessions on this computer, and the agents that a person can use for them. Clones share it.
#[derive(Clone)]
pub struct Host {
    store: Store,
    attachments: Attachments,
    /// The threads that wait for the disks of the runs. Runs share them, apart from attachments.
    checks: Disks,
    /// Gives agents their variables.
    shell: Arc<Path>,
    /// Empty before the shell is read, after that has failed, and after an agent was not found.
    found: Arc<Mutex<Option<Arc<Found>>>>,
    runs: Runs,
}

impl Host {
    /// Opens the database, and creates it if there is none. Agents get the variables of this login
    /// shell.
    pub async fn open(database: &Path, shell: &Path) -> Result<Self, StoreError> {
        let store = Store::open(database).await?;
        Ok(Self {
            attachments: Attachments::open(&store).await?,
            checks: Disks::new(),
            store,
            shell: shell.into(),
            found: Arc::default(),
            runs: Runs::default(),
        })
    }

    /// Waits for sessions with a higher revision, and returns them. With 0 it returns all at once.
    /// Another host counts from the beginning again, so nobody may keep a revision for it.
    pub async fn sessions_after(&self, revision: u64) -> Vec<SessionSummary> {
        self.store.sessions_after(revision).await
    }

    /// Waits for events with a higher number, also while no agent runs, and returns at most 1,000 of
    /// them. When events could not be stored, the stored ones come first, and then the reason.
    pub async fn events_after(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        // Nobody tells of events that were stored before this host has opened the database.
        let events = self.store.events_after(session, number).await?;
        if !events.is_empty() {
            return Ok(events);
        }
        let written = self.store.written_after(session, number).await;
        let events = self.store.events_after(session, number).await?;
        match written {
            Err(failure) if events.is_empty() => Err(failure),
            _ => Ok(events),
        }
    }

    /// The last events with a lower number, the oldest first. There are at most 1,000 of them, and
    /// fewer if they are longer than 4 MiB together.
    pub async fn events_before(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        self.store.events_before(session, number).await
    }

    /// The event with this number, if the session has one.
    pub async fn event(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Option<SessionEvent>, StoreError> {
        self.store.event(session, number).await
    }

    /// The request that the event with this number asks. Fails if that event asks nothing.
    pub async fn request(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<evomix_protocol::Request, StoreError> {
        match self.event(session, number).await? {
            Some(SessionEvent {
                event: Event::Asked { request, .. },
                ..
            }) => Ok(*request),
            _ => Err(StoreError::NoRequest { number }),
        }
    }

    /// Keeps something that a person adds to a message, until that is sent. A picture, and whatever has
    /// no file of its own, is copied.
    pub async fn attach(&self, source: Source) -> Result<Attachment, AttachError> {
        self.attachments.add(source).await
    }

    /// Where the copy of an attachment is, if there is one.
    pub fn copy_of(&self, attachment: &Attachment) -> Option<String> {
        self.attachments.files().copy(attachment)
    }

    /// Removes something that was attached and never sent. Does nothing if it was.
    pub async fn detach(&self, attachment: &str) -> Result<(), StoreError> {
        self.attachments.remove(attachment).await
    }

    /// Removes what earlier hosts have left, except these attachments, which are still in drafts.
    /// What was sent stays with its session. Returns what could not be removed.
    pub async fn keep_attachments(&self, ids: &[String]) -> Vec<Uncleaned> {
        self.attachments.keep_only(ids).await
    }

    /// Removes the attachments of deleted sessions. Returns what could not be removed.
    pub async fn clean_attachments(&self) -> Vec<Uncleaned> {
        self.attachments.clean().await
    }
}
