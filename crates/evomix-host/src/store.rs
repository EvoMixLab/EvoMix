mod attachments;
mod error;
mod journal;
mod list;
mod news;
mod open;
pub(crate) mod state;
mod stored;
mod titles;

use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use evomix_protocol::SessionSummary;
use sqlx::query::QueryAs;
use sqlx::sqlite::{Sqlite, SqliteArguments};
use sqlx::{SqlitePool, query_as};
use tokio::task::{AbortHandle, JoinError};

use crate::{Event, MessageId, SessionEvent, SessionId};

pub use error::StoreError;
pub(crate) use journal::{Journal, Progress};
use list::List;
use news::News;
pub(crate) use stored::Stored;

/// How many events one read returns at most, so that it holds the connection only briefly.
const PAGE: u32 = 1000;

/// The event with which a page of earlier events reaches this length is the last on it.
const PAGE_BYTES: u32 = 4 * 1024 * 1024;

/// A query for events. Each row has the number and the body of one.
type Events = QueryAs<'static, Sqlite, (u64, String), SqliteArguments>;

/// The database of sessions and their events. Clones share it, and one host at a time can have it
/// open.
#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
    list: List,
    news: News,
    path: Arc<Path>,
    /// Keeps other hosts away until the last clone is gone.
    lock: Arc<open::Lock>,
}

impl Store {
    /// Opens the database in this file, and creates it if there is none. A session that was still
    /// running when its host ended gets [`Event::Interrupted`].
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        let lock = open::lock(path).await?;
        let pool = open::database(path).await?;
        match sessions(&pool).await {
            Ok(list) => Ok(Self {
                pool,
                list,
                news: News::default(),
                path: path.into(),
                lock: Arc::new(lock),
            }),
            Err(error) => {
                pool.close().await;
                Err(StoreError::from_sqlite(path, error))
            }
        }
    }

    /// Closes the database for all clones, so that another host can open it.
    pub(crate) async fn close(&self) {
        self.pool.close().await;
        self.lock.release();
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Waits for sessions with a higher revision than this, and returns them.
    ///
    /// The sessions that are there at the start have the revision 1, and each change gets the next
    /// number. So 0 returns all of them at once, also when there are none, and 1 then waits for the
    /// first change.
    pub async fn sessions_after(&self, revision: u64) -> Vec<SessionSummary> {
        self.list.after(revision).await
    }

    /// The stored events with a higher number than this, at most 1,000 of them.
    pub async fn events_after(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        let query = "SELECT number, body FROM event WHERE session = ? AND number > ? \
                     ORDER BY number LIMIT ?";
        let query = query_as(query)
            .bind(session.0.clone())
            .bind(integer(number))
            .bind(PAGE);
        self.events(session, query).await
    }

    /// Waits until this host has stored an event with a higher number, or has failed to store one.
    pub(crate) async fn written_after(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<(), StoreError> {
        self.news.after(session, number).await
    }

    /// The last stored events with a lower number than this, the oldest first. There are at most
    /// 1,000 of them, and fewer if they are longer than 4 MiB together.
    pub async fn events_before(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        // The lengths come first, so that events that do not fit are never held in memory.
        let query = "WITH page AS ( \
                         SELECT number, octet_length(body) AS length FROM event \
                         WHERE session = ?1 AND number < ?2 ORDER BY number DESC LIMIT ?3 \
                     ), newer AS ( \
                         SELECT number, SUM(length) OVER (ORDER BY number DESC) - length AS length \
                         FROM page \
                     ) \
                     SELECT number, body FROM event WHERE session = ?1 AND number < ?2 \
                     AND number >= (SELECT MIN(number) FROM newer WHERE length < ?4) \
                     ORDER BY number";
        let query = query_as(query)
            .bind(session.0.clone())
            .bind(integer(number))
            .bind(PAGE)
            .bind(PAGE_BYTES);
        self.events(session, query).await
    }

    /// The event with this number, if the session has one.
    pub async fn event(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Option<SessionEvent>, StoreError> {
        let query = "SELECT number, body FROM event WHERE session = ? AND number = ?";
        let query = query_as(query)
            .bind(session.0.clone())
            .bind(integer(number));
        Ok(self.events(session, query).await?.pop())
    }

    /// The message with this identifier, if the session has one.
    pub(crate) async fn message(
        &self,
        session: &SessionId,
        id: &MessageId,
    ) -> Result<Option<SessionEvent>, StoreError> {
        let query = "SELECT number, body FROM event WHERE session = ? AND message_id = ?";
        let query = query_as(query).bind(session.0.clone()).bind(id.0.clone());
        Ok(self.events(session, query).await?.pop())
    }

    async fn events(
        &self,
        session: &SessionId,
        query: Events,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        let pool = self.pool.clone();
        let rows = self.read(async move { query.fetch_all(&pool).await });
        let rows = rows.await?.into_iter();
        rows.map(|row| self.entry(session, row)).collect()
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
    pub(crate) fn joined<T>(&self, finished: Result<T, JoinError>) -> Result<T, StoreError> {
        finished.map_err(|error| match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(error) => StoreError::failed(&self.path, error),
        })
    }

    /// An event as it is stored.
    fn entry(
        &self,
        session: &SessionId,
        (number, body): (u64, String),
    ) -> Result<SessionEvent, StoreError> {
        let event: Event = serde_json::from_str(&body).map_err(|error| {
            let session = &session.0;
            let reason = format!("event {number} of session {session} cannot be read: {error}");
            StoreError::failed(&self.path, reason)
        })?;
        Ok(SessionEvent { number, event })
    }

    fn broken(&self, error: sqlx::Error) -> StoreError {
        StoreError::from_sqlite(&self.path, error)
    }
}

/// The sessions of a database that has just been opened. Nothing runs in them any more.
async fn sessions(pool: &SqlitePool) -> sqlx::Result<List> {
    journal::interrupt_running(pool).await?;
    List::read(pool).await
}

/// SQLite has no larger numbers.
fn integer(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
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
    use std::sync::mpsc;
    use std::task::Poll;
    use std::thread;
    use std::time::{Duration, Instant};

    use evomix_protocol::AgentKind;
    use tokio::task::yield_now;

    use super::*;
    use crate::NewSession;

    /// A connection is idle again only a moment after its last use.
    async fn until_idle(store: &Store) {
        while store.pool.num_idle() == 0 {
            yield_now().await;
        }
    }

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
            until_idle(&store).await;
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

    /// Otherwise a title that comes in between would not reach the list.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn nobody_else_writes_until_the_list_has_a_new_session()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let new = NewSession {
            id: SessionId("s".to_owned()),
            agent: AgentKind::Codex,
            folder: folder.path().to_owned(),
            model: None,
            message: MessageId("m".to_owned()),
            text: "Fix the login".to_owned(),
            attachments: Vec::new(),
        };
        until_idle(&store).await;

        // On a thread of its own, because this one waits for the list.
        let (watched, (sends, holds)) = (store.clone(), mpsc::channel());
        let watching = thread::spawn(move || {
            watched.list.hold(|| {
                let _ = sends.send(());
                while watched.pool.num_idle() > 0 {
                    thread::yield_now();
                }
                let begun = Instant::now();
                while watched.pool.num_idle() == 0 && begun.elapsed() < Duration::from_millis(200) {
                    thread::yield_now();
                }
                watched.pool.num_idle() == 0
            })
        });
        holds.recv()?;
        Journal::create(&store, &new, Vec::new()).await?;

        let is_kept = watching.join();
        assert!(matches!(is_kept, Ok(true)), "{is_kept:?}");
        Ok(())
    }

    #[tokio::test]
    async fn another_host_has_to_wait_until_the_database_is_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sessions.db");
        let store = Store::open(&path).await?;
        // As a commit on a slow disk does.
        let in_use = store.pool.acquire().await?;
        let closing = store.clone();
        let closing = tokio::spawn(async move { closing.close().await });
        while !store.pool.is_closed() {
            yield_now().await;
        }

        let early = open::lock(&path).await;
        assert!(matches!(early, Err(StoreError::InUse { .. })), "{early:?}");

        drop(in_use);
        closing.await?;
        open::lock(&path).await?;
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
