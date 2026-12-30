use std::os::unix::ffi::OsStrExt;
use std::time::{SystemTime, UNIX_EPOCH};

use evomix_protocol::SessionState;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};
use tokio::sync::watch;

use super::list::stored_state;
use super::state::Standing;
use super::{Store, StoreError, integer};
use crate::{Event, MessageId, NewSession, SessionEvent, SessionId};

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
    standing: Standing,
    /// Events that are not stored yet.
    events: Vec<Event>,
    progress: watch::Sender<Progress>,
    failure: Option<StoreError>,
}

impl Journal {
    /// Stores a new session, which is running from now on. Its first message has the number 1.
    pub async fn create(store: &Store, new: &NewSession) -> Result<Self, StoreError> {
        let first = Event::Message {
            id: new.message.clone(),
            text: new.text.clone(),
        };
        let mut standing = Standing::new(SessionState::Working);
        standing.add(&first, now());
        let number = insert_session(&store.pool, new, &standing, first)
            .await
            .map_err(|error| store.broken(error))?;
        store.list.add(new, &standing);
        store.news.add(&new.id, Ok(number));
        let progress = Progress { number, end: None };
        Ok(Self {
            store: store.clone(),
            session: new.id.clone(),
            standing,
            events: Vec::new(),
            progress: watch::Sender::new(progress),
            failure: None,
        })
    }

    pub fn progress(&self) -> watch::Receiver<Progress> {
        self.progress.subscribe()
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

    /// Stores the last events, and records that the session is over.
    pub async fn end(mut self, last: Vec<Event>) {
        self.add(last);
        if self.failure.is_none() {
            let _ = self.commit(true).await;
        }
        let list = &self.store.list;
        list.change(&self.session, |summary| summary.running = false);
        let end = self.failure.take().map_or(Ok(()), Err);
        // Whoever learns that the session is over may open the database again at once.
        drop(self.store);
        self.progress
            .send_modify(|progress| progress.end = Some(end));
    }

    async fn commit(&mut self, is_over: bool) -> Result<u64, StoreError> {
        let before = self.standing.clone();
        let now = now();
        for event in &self.events {
            self.standing.add(event, now);
        }
        let has_changed = is_over || self.standing != before;
        let written = self.write(has_changed, !is_over).await;
        let written = written.map_err(|error| self.store.broken(error));
        self.events.clear();
        // The list comes first, so that it is up to date for whoever learns of the events.
        let (store, standing) = (&self.store, &self.standing);
        store.list.change(&self.session, |summary| {
            if written.is_err() {
                summary.state = SessionState::Failed;
                return;
            }
            summary.title.clone_from(&standing.title);
            summary.state = standing.state;
            summary.last_message = standing.last_message;
            summary.running = !is_over;
        });
        store.news.add(&self.session, written.clone());
        match &written {
            Ok(number) => self
                .progress
                .send_modify(|progress| progress.number = *number),
            Err(failure) => self.failure = Some(failure.clone()),
        }
        written
    }

    /// Stores the events and what they change in their session, or nothing. Returns the number of the
    /// last event.
    async fn write(&self, has_changed: bool, running: bool) -> sqlx::Result<u64> {
        let mut transaction = self.store.pool.begin().await?;
        let number = insert(&mut transaction, &self.session, &self.events).await?;
        if has_changed {
            let query = "UPDATE session SET title = ?, state = ?, resume = ?, taken = ?, \
                         last_message = ?, running = ? WHERE id = ?";
            sqlx::query(query)
                .bind(&self.standing.title)
                .bind(self.standing.state.stored())
                .bind(&self.standing.resume)
                .bind(integer(self.standing.taken))
                .bind(integer(self.standing.last_message))
                .bind(running)
                .bind(&self.session.0)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(number)
    }
}

/// Milliseconds since 1970.
fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(u64::MAX)
}

/// Stores a new session with its first event, and returns the number of that.
async fn insert_session(
    pool: &SqlitePool,
    new: &NewSession,
    standing: &Standing,
    first: Event,
) -> sqlx::Result<u64> {
    let mut transaction = pool.begin().await?;
    let query = "INSERT INTO session \
                 (id, agent, folder, running, title, state, model, last_message) \
                 VALUES (?, ?, ?, 1, ?, ?, ?, ?)";
    sqlx::query(query)
        .bind(&new.id.0)
        .bind(new.agent.stored())
        .bind(new.folder.as_os_str().as_bytes())
        .bind(&standing.title)
        .bind(standing.state.stored())
        .bind(&new.model)
        .bind(integer(standing.last_message))
        .execute(&mut *transaction)
        .await?;
    let number = insert(&mut transaction, &new.id, &[first]).await?;
    transaction.commit().await?;
    Ok(number)
}

/// Adds `Interrupted` to every session that is still marked as running. Their host is gone, because
/// this one has the database to itself. Nothing is sent to an agent again, because it may have acted
/// on a message already.
pub(super) async fn interrupt_running(pool: &SqlitePool) -> sqlx::Result<()> {
    let mut transaction = pool.begin().await?;
    let running: Vec<(String, String)> =
        sqlx::query_as("SELECT id, state FROM session WHERE running")
            .fetch_all(&mut *transaction)
            .await?;
    for (id, state) in running {
        let mut standing = Standing::new(stored_state(&id, &state)?);
        standing.add(&Event::Interrupted, now());
        sqlx::query("UPDATE session SET state = ?, running = 0 WHERE id = ?")
            .bind(standing.state.stored())
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
        insert(&mut transaction, &SessionId(id), &[Event::Interrupted]).await?;
    }
    transaction.commit().await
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
    use std::path::Path;

    use evomix_protocol::AgentKind;

    use super::*;

    /// Stores a session with one message in this folder.
    async fn created(folder: &Path) -> Result<(Store, Journal), StoreError> {
        let store = Store::open(&folder.join("sessions.db")).await?;
        let new = NewSession {
            id: SessionId("s".to_owned()),
            agent: AgentKind::Codex,
            folder: folder.to_owned(),
            model: None,
            message: MessageId("m".to_owned()),
            text: "Fix the login".to_owned(),
        };
        let journal = Journal::create(&store, &new).await?;
        Ok((store, journal))
    }

    #[tokio::test]
    async fn one_write_can_hold_many_events() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (store, mut journal) = created(folder.path()).await?;

        journal.add(vec![Event::Waiting; 10_000]);
        assert!(journal.record().await);

        assert_eq!(journal.progress().borrow().number, 10_001);
        let last = store.events_after(&journal.session, 10_000).await?;
        assert_eq!(last.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn the_list_tells_only_what_it_shows() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (store, mut journal) = created(folder.path()).await?;
        for (event, revision) in [
            (Event::Text("piece".to_owned()), 2),
            (Event::Taken { through: 1 }, 2),
            (Event::Waiting, 3),
            (Event::Waiting, 3),
            (Event::Text("piece".to_owned()), 4),
        ] {
            let case = format!("{event:?}");
            journal.add(vec![event]);
            assert!(journal.record().await);
            let list = store.sessions_after(0).await;
            assert_eq!(list[0].revision, revision, "{case}");
        }

        journal.end(vec![Event::Stopped]).await;
        let list = store.sessions_after(0).await;
        assert_eq!(list[0].revision, 5, "its state and its end are one change");
        Ok(())
    }
}
