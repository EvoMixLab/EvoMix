use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};
use tokio::sync::watch;

use super::{Store, StoreError};
use crate::{Event, MessageId, SessionEvent, SessionId};

const ROWS_PER_STATEMENT: usize = 500;

/// How far a running session has got.
#[derive(Debug, Clone, Default)]
pub(crate) struct Progress {
    /// The number of the last stored event.
    pub number: u64,
    /// Set after the last event, with the reason if not everything could be stored.
    pub end: Option<Result<(), StoreError>>,
}

/// What a running session writes. It is the only writer of its session.
pub(crate) struct Journal {
    store: Store,
    session: SessionId,
    /// Events that are not stored yet.
    events: Vec<Event>,
    progress: watch::Sender<Progress>,
    failure: Option<StoreError>,
}

impl Journal {
    /// Records a new session, which is running from now on.
    pub async fn create(
        store: &Store,
        agent: &str,
        folder: &Path,
    ) -> Result<(Self, watch::Receiver<Progress>), StoreError> {
        let id = insert_session(&store.pool, agent, folder)
            .await
            .map_err(|error| store.broken(error))?;
        let (progress, readers) = watch::channel(Progress::default());
        let journal = Self {
            store: store.clone(),
            session: SessionId(id),
            events: Vec::new(),
            progress,
            failure: None,
        };
        Ok((journal, readers))
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn add(&mut self, events: Vec<Event>) {
        self.events.extend(events);
    }

    /// Stores the added events, and then lets readers see them. Returns false once storing has
    /// failed. Dropping it half way could store events twice.
    pub async fn record(&mut self) -> bool {
        if self.failure.is_some() {
            self.events.clear();
        } else if !self.events.is_empty() {
            let _ = self.commit(false).await;
        }
        self.failure.is_none()
    }

    /// The message with this identifier, if it has been stored.
    pub async fn known(&self, id: &MessageId) -> Result<Option<SessionEvent>, StoreError> {
        self.store.message(&self.session, id).await
    }

    /// Stores a message from a person, and returns its number.
    pub async fn message(&mut self, id: MessageId, text: String) -> Result<u64, StoreError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        self.add(vec![Event::Message { id, text }]);
        self.commit(false).await
    }

    /// Stores the last event, and records that the session is over.
    pub async fn end(mut self, last: Event) {
        self.add(vec![last]);
        if self.failure.is_none() {
            let _ = self.commit(true).await;
        }
        let end = self.failure.take().map_or(Ok(()), Err);
        // Whoever learns that the session is over may open the database again at once.
        drop(self.store);
        self.progress
            .send_modify(|progress| progress.end = Some(end));
    }

    async fn commit(&mut self, last: bool) -> Result<u64, StoreError> {
        match append(&self.store, &self.session, &self.events, last).await {
            Ok(number) => {
                self.events.clear();
                self.progress
                    .send_modify(|progress| progress.number = number);
                Ok(number)
            }
            Err(error) => {
                self.events.clear();
                let failure = self.store.broken(error);
                Err(self.failure.insert(failure).clone())
            }
        }
    }
}

/// Records a new session, and returns its identifier.
async fn insert_session(pool: &SqlitePool, agent: &str, folder: &Path) -> sqlx::Result<String> {
    let query = "INSERT INTO session (id, agent, folder, running) \
                 VALUES (lower(hex(randomblob(16))), ?, ?, 1) RETURNING id";
    // Committed by itself, because sqlx stops at the returned row and drops the error of a commit
    // that only the end of the statement would make.
    let mut transaction = pool.begin().await?;
    let id = sqlx::query_scalar(query)
        .bind(agent)
        .bind(folder.as_os_str().as_bytes())
        .fetch_one(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(id)
}

/// Adds `Interrupted` to every session that is still marked as running. Their host is gone, because
/// this one has the database to itself. Nothing is sent to an agent again, because it may have acted
/// on a message already.
pub(super) async fn interrupt_running(pool: &SqlitePool) -> sqlx::Result<()> {
    let mut transaction = pool.begin().await?;
    let running: Vec<String> = sqlx::query_scalar("SELECT id FROM session WHERE running")
        .fetch_all(&mut *transaction)
        .await?;
    for id in running {
        insert(&mut transaction, &SessionId(id), &[Event::Interrupted]).await?;
    }
    sqlx::query("UPDATE session SET running = 0 WHERE running")
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await
}

/// Stores events with the next numbers of their session, and returns the last one. With `last`, the
/// session stops running in the same transaction.
async fn append(
    store: &Store,
    session: &SessionId,
    events: &[Event],
    last: bool,
) -> sqlx::Result<u64> {
    let mut transaction = store.pool.begin().await?;
    let number = insert(&mut transaction, session, events).await?;
    if last {
        sqlx::query("UPDATE session SET running = 0 WHERE id = ?")
            .bind(&session.0)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(number)
}

async fn insert(
    connection: &mut SqliteConnection,
    session: &SessionId,
    events: &[Event],
) -> sqlx::Result<u64> {
    let query = "SELECT COALESCE(MAX(number), 0) FROM event WHERE session = ?";
    let before: i64 = sqlx::query_scalar(query)
        .bind(&session.0)
        .fetch_one(&mut *connection)
        .await?;
    let mut rows = Vec::new();
    for (number, event) in (before + 1..).zip(events) {
        let body =
            serde_json::to_string(event).map_err(|error| sqlx::Error::Encode(error.into()))?;
        let message = match event {
            Event::Message { id, .. } => Some(id.0.as_str()),
            _ => None,
        };
        rows.push((number, body, message));
    }
    // One statement can only take a limited number of values.
    for rows in rows.chunks(ROWS_PER_STATEMENT) {
        let mut query =
            QueryBuilder::<Sqlite>::new("INSERT INTO event (session, number, body, message_id) ");
        query.push_values(rows, |mut row, (number, body, message)| {
            row.push_bind(&session.0)
                .push_bind(number)
                .push_bind(body)
                .push_bind(message);
        });
        query.build().execute(&mut *connection).await?;
    }
    let last = rows.last().map_or(before, |(number, ..)| *number);
    u64::try_from(last).map_err(|error| sqlx::Error::Decode(error.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_write_can_hold_many_events() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let (mut journal, progress) = Journal::create(&store, "agent", folder.path()).await?;

        journal.add(vec![Event::Waiting; 10_000]);
        assert!(journal.record().await);

        assert_eq!(progress.borrow().number, 10_000);
        let last = store.events_after(journal.session(), 9_999).await?;
        assert_eq!(last.len(), 1);
        Ok(())
    }
}
