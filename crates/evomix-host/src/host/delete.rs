use super::{DeleteError, Host};
use crate::{SessionId, Uncleaned};

impl Host {
    /// Stops the agent of a session with everything that it has started, and deletes the session for
    /// good. Deleting it again does nothing. After an error, nothing was deleted. Otherwise returns
    /// what could not be removed, and the next start tries that again.
    pub async fn delete(&self, session: &SessionId) -> Result<Vec<Uncleaned>, DeleteError> {
        let (host, session) = (self.clone(), session.clone());
        // On a task of its own, so that it ends also when nobody waits for it.
        let work = async move { host.delete_now(&session).await };
        self.store.on_own_task(work).await?
    }

    async fn delete_now(&self, session: &SessionId) -> Result<Vec<Uncleaned>, DeleteError> {
        let run = self.runs.of(session).await;
        // Locked until the end, because closing waits for the locks.
        let run = run.lock().await;
        if let Some(run) = &*run {
            run.stop().await;
        }
        if let Some(reason) = self.store.take_left(session) {
            return Err(DeleteError::NotStopped(reason));
        }
        self.store.delete(session).await?;
        Ok(self.clean_attachments().await)
    }

    /// The log of the database still has what was deleted. Returns why it could not be emptied.
    pub(super) async fn clean_log(&self) -> Option<Uncleaned> {
        let (reason, attachment) = (self.store.clean_log().await.err()?, None);
        Some(Uncleaned { attachment, reason })
    }
}
