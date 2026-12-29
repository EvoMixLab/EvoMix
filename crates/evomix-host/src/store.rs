mod error;
mod journal;
mod open;

use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlx::SqlitePool;
use tokio::task::{AbortHandle, JoinError};

use crate::{Event, MessageId, SessionEvent, SessionId};

pub use error::StoreError;
pub(crate) use journal::{Journal, Progress};

/// How many events one read returns at most, so that it holds the connection only briefly.
const PAGE: u32 = 1000;

/// The database of sessions and their events. Clones share it, and one host at a time can have it
/// open.
#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
    path: Arc<Path>,
    /// Keeps other hosts away until the last clone is gone.
    _lock: Arc<open::Lock>,
}

/// A session as the database records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub id: SessionId,
    /// The name of the agent's program.
    pub agent: String,
    pub folder: PathBuf,
}

impl Store {
    /// Opens the database in this file, and creates it if there is none. A session that was still
    /// running when its host ended gets [`Event::Interrupted`].
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        let lock = open::lock(path).await?;
        let pool = open::database(path).await?;
        if let Err(error) = journal::interrupt_running(&pool).await {
            pool.close().await;
            return Err(StoreError::from_sqlite(path, error));
        }
        Ok(Self {
            pool,
            path: path.into(),
            _lock: Arc::new(lock),
        })
    }

    pub async fn sessions(&self) -> Result<Vec<StoredSession>, StoreError> {
        let query = sqlx::query_as("SELECT id, agent, folder FROM session ORDER BY rowid");
        let pool = self.pool.clone();
        let rows: Vec<(String, String, Vec<u8>)> = self
            .read(async move { query.fetch_all(&pool).await })
            .await?;
        let session = |(id, agent, folder)| StoredSession {
            id: SessionId(id),
            agent,
            folder: OsString::from_vec(folder).into(),
        };
        Ok(rows.into_iter().map(session).collect())
    }

    /// The stored events with a higher number than this, at most 1,000 of them.
    pub async fn events_after(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        let query = "SELECT number, body FROM event WHERE session = ? AND number > ? \
                     ORDER BY number LIMIT ?";
        let query = sqlx::query_as(query)
            .bind(session.0.clone())
            .bind(i64::try_from(number).unwrap_or(i64::MAX))
            .bind(PAGE);
        let pool = self.pool.clone();
        let rows: Vec<(i64, String)> = self
            .read(async move { query.fetch_all(&pool).await })
            .await?;
        rows.into_iter()
            .map(|row| self.entry(session, row))
            .collect()
    }

    /// The message with this identifier, if the session has one.
    pub(crate) async fn message(
        &self,
        session: &SessionId,
        id: &MessageId,
    ) -> Result<Option<SessionEvent>, StoreError> {
        let query = "SELECT number, body FROM event WHERE session = ? AND message_id = ?";
        let query = sqlx::query_as(query)
            .bind(session.0.clone())
            .bind(id.0.clone());
        let pool = self.pool.clone();
        let row: Option<(i64, String)> = self
            .read(async move { query.fetch_optional(&pool).await })
            .await?;
        row.map(|row| self.entry(session, row)).transpose()
    }

    /// Does work on a task of its own, which goes on even when the caller stops waiting.
    pub(crate) async fn on_own_task<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.joined(tokio::spawn(work).await)
    }

    /// Reads on a task of its own, so that a reader that looks away does not keep the connection.
    async fn read<T: Send + 'static>(
        &self,
        query: impl Future<Output = sqlx::Result<T>> + Send + 'static,
    ) -> Result<T, StoreError> {
        let task = tokio::spawn(query);
        // Otherwise the reads that a `select!` loop gives up pile up and hold up every session.
        let _given_up = AbortOnDrop(task.abort_handle());
        let result = self.joined(task.await)?;
        result.map_err(|error| self.broken(error))
    }

    /// What a task returned. A panic in it goes on in the caller.
    fn joined<T>(&self, finished: Result<T, JoinError>) -> Result<T, StoreError> {
        finished.map_err(|error| match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(error) => StoreError::failed(&self.path, error),
        })
    }

    /// An event as it is stored.
    fn entry(
        &self,
        session: &SessionId,
        (number, body): (i64, String),
    ) -> Result<SessionEvent, StoreError> {
        let unreadable = |reason: &dyn fmt::Display| {
            let session = &session.0;
            let reason = format!("event {number} of session {session} cannot be read: {reason}");
            StoreError::failed(&self.path, reason)
        };
        let event: Event = serde_json::from_str(&body).map_err(|error| unreadable(&error))?;
        let number = u64::try_from(number).map_err(|error| unreadable(&error))?;
        Ok(SessionEvent { number, event })
    }

    fn broken(&self, error: sqlx::Error) -> StoreError {
        StoreError::from_sqlite(&self.path, error)
    }
}

/// Ends a task when it is dropped.
struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;
    use std::pin::pin;
    use std::task::Poll;

    use tokio::task::yield_now;

    use super::*;

    #[tokio::test]
    async fn a_read_that_is_given_up_leaves_the_connection_open()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        // A temporary table lasts only as long as the connection that made it.
        let marker = sqlx::query("CREATE TEMP TABLE kept (x)");
        marker.execute(&store.pool).await?;

        // An idle connection is handed out at once: a read given up while it waited for one, as in
        // a `select!` loop whose other branch wins, closed the only connection.
        for _ in 0..50 {
            while store.pool.num_idle() == 0 {
                yield_now().await;
            }
            let mut acquiring = pin!(store.pool.acquire());
            let acquired = poll_fn(|context| Poll::Ready(acquiring.as_mut().poll(context))).await;
            assert!(matches!(acquired, Poll::Ready(Ok(_))), "{acquired:?}");
        }

        // The same, with reads given up at one stage of their work or another.
        let session = SessionId(String::new());
        for turns in (0..4).cycle().take(200) {
            let mut read = pin!(store.events_after(&session, 0));
            let _ = poll_fn(|context| Poll::Ready(read.as_mut().poll(context))).await;
            for _ in 0..turns {
                yield_now().await;
            }
        }

        let still_there = sqlx::query("SELECT x FROM kept");
        still_there.fetch_all(&store.pool).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_panic_on_a_task_of_its_own_reaches_the_caller()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let work = async { panic!("a broken adapter") };

        let caller = tokio::spawn(async move { store.on_own_task::<()>(work).await });

        assert!(caller.await.is_err_and(|error| error.is_panic()));
        Ok(())
    }
}
