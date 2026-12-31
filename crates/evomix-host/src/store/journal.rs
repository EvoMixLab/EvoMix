use std::os::unix::ffi::OsStrExt;
use std::time::{SystemTime, UNIX_EPOCH};

use evomix_protocol::SessionState;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};
use tokio::sync::watch;

use super::attachments::{claim, missing};
use super::list::stored_state;
use super::state::{Standing, for_the_next_agent};
use super::{Store, StoreError, Stored, integer};
use crate::message::Message;
use crate::{Attachment, Event, MessageId, NewSession, SendError, SessionEvent, SessionId};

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
    /// Whether the agent runs, as the database has it.
    running: bool,
    /// Events that are not stored yet.
    events: Vec<Event>,
    progress: watch::Sender<Progress>,
    failure: Option<StoreError>,
}

impl Journal {
    /// Stores a new session, which is running from now on. Its first message has the number 1.
    pub async fn create(
        store: &Store,
        new: &NewSession,
        attachments: Vec<Attachment>,
    ) -> Result<Self, SendError> {
        let first = Event::Message {
            id: new.message.clone(),
            text: new.text.clone(),
            attachments,
        };
        let mut standing = Standing::new(SessionState::Working);
        standing.add(1, &first, now());
        let number = insert_session(&store.pool, new, &standing, first)
            .await
            .map_err(|error| error.told(store))?;
        store.list.add(new, &standing);
        store.news.add(&new.id, Ok(number));
        let progress = Progress { number, end: None };
        Ok(Self {
            store: store.clone(),
            session: new.id.clone(),
            standing,
            running: true,
            events: Vec::new(),
            progress: watch::Sender::new(progress),
            failure: None,
        })
    }

    /// Adds a message to a session that nothing runs, and which is running from now on. `failure` is
    /// what kept the run before it from storing its end. Returns also the messages that the agent does
    /// not know, and the new one is the last of them.
    pub async fn go_on(
        store: &Store,
        stored: Stored,
        failure: Option<StoreError>,
        message: Message,
    ) -> Result<(Self, Vec<(u64, Message)>), SendError> {
        let taken = stored.standing.taken;
        let messages = store.messages_after(&stored.id, taken).await?;
        let mut waiting = for_the_next_agent(messages);
        let end = failure.map(|failure| {
            let name = stored.agent.name();
            let reason = format!(
                "EvoMix could not save what {name} did, so it stopped {name}.\n\
                 {name} may have done a part of the work.\n{failure}"
            );
            [Event::Failed(reason), Event::Waiting, Event::Stopped]
        });
        let new = Event::from(message.clone());
        let mut journal = Self {
            store: store.clone(),
            session: stored.id,
            standing: stored.standing,
            running: false,
            events: end.into_iter().flatten().chain([new]).collect(),
            progress: watch::Sender::new(Progress {
                number: stored.number,
                end: None,
            }),
            failure: None,
        };
        // A failure is only for the sender, because nothing else has changed.
        let number = journal.write(true).await?;
        waiting.push((number, message));
        Ok((journal, waiting))
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The agent's own identifier of the session, if it can go on with that.
    pub fn resume(&self) -> Option<String> {
        self.standing.resume.clone()
    }

    pub fn progress(&self) -> watch::Receiver<Progress> {
        self.progress.subscribe()
    }

    /// The number of the last stored event.
    pub fn number(&self) -> u64 {
        self.progress.borrow().number
    }

    pub fn add(&mut self, events: Vec<Event>) {
        self.events.extend(events);
    }

    /// Dropping it half way loses the events it has taken, so it must run to the end.
    pub async fn record(&mut self) -> bool {
        if self.failure.is_some() {
            self.events.clear();
        } else if !self.events.is_empty() {
            let _ = self.commit(true).await;
        }
        self.failure.is_none()
    }

    /// The message with this identifier, if it has been stored.
    pub async fn known(&self, id: &MessageId) -> Result<Option<SessionEvent>, StoreError> {
        self.store.message(&self.session, id).await
    }

    /// Stores a message from a person, and returns its number.
    pub async fn message(&mut self, message: Message) -> Result<u64, SendError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone().into());
        }
        self.add(vec![message.into()]);
        let number = self.commit(true).await;
        if matches!(number, Err(SendError::Attachments(_))) {
            // What was added before it still has to be stored.
            self.events.pop();
        }
        number
    }

    /// Stores the last events, and records that the session is over.
    pub async fn end(mut self, last: Vec<Event>) {
        self.add(last);
        if self.failure.is_none() {
            let _ = self.commit(false).await;
        }
        let list = &self.store.list;
        list.change(&self.session, |summary| summary.running = false);
        let end = self.failure.take().map_or(Ok(()), Err);
        // Whoever learns that the session is over may open the database again at once.
        drop(self.store);
        self.progress
            .send_modify(|progress| progress.end = Some(end));
    }

    /// Stores the added events. A failure is final for this run, and everybody learns of it.
    async fn commit(&mut self, running: bool) -> Result<u64, SendError> {
        let written = self.write(running).await;
        if let Err(SendError::Store(failure)) = &written {
            self.events.clear();
            let store = &self.store;
            // The agent is stopped, so nobody can answer it any more.
            store.list.change(&self.session, |summary| {
                summary.state = SessionState::Failed;
                summary.requests.clear();
                summary.waits_since = None;
            });
            let unsaved = StoreError::Unsaved(Box::new(failure.clone()));
            store.news.add(&self.session, Err(unsaved));
            self.failure = Some(failure.clone());
        }
        written
    }

    /// Stores the added events and what they change in their session, or nothing. Returns the number
    /// of the last event.
    async fn write(&mut self, running: bool) -> Result<u64, SendError> {
        let mut standing = self.standing.clone();
        let now = now();
        let before = self.number();
        let mut numbers = before + 1..;
        let mut events = Vec::with_capacity(self.events.len());
        for event in self.events.drain(..) {
            let replaced = standing.replaced_by(&event);
            for (event, number) in replaced.into_iter().chain([event]).zip(&mut numbers) {
                standing.add(number, &event, now);
                events.push(event);
            }
        }
        let has_changed = standing != self.standing || running != self.running;
        let changed = has_changed.then_some((&standing, running));
        let pool = &self.store.pool;
        let written = insert_events(pool, &self.session, before, &events, changed).await;
        let number = match written {
            Ok(number) => number,
            Err(error) => {
                self.events = events;
                return Err(error.told(&self.store));
            }
        };
        (self.standing, self.running) = (standing, running);
        // The list comes first, so that it is up to date for whoever learns of the events.
        let (store, standing) = (&self.store, &self.standing);
        store.list.change(&self.session, |summary| {
            summary.title.clone_from(&standing.title);
            summary.state = standing.state();
            summary.last_message = standing.last_message;
            summary.requests = standing.requests();
            summary.waits_since = standing.waits_since();
            summary.running = running;
        });
        store.news.add(&self.session, Ok(number));
        self.progress
            .send_modify(|progress| progress.number = number);
        Ok(number)
    }
}

/// Why events cannot be stored. Nothing of them is stored then.
enum Unstored {
    /// This one is attached to a message, and has gone or belongs to another session.
    Attachment(String),
    Database(sqlx::Error),
}

impl Unstored {
    fn told(self, store: &Store) -> SendError {
        match self {
            Self::Attachment(id) => missing(id).into(),
            Self::Database(error) => store.broken(error).into(),
        }
    }
}

impl From<sqlx::Error> for Unstored {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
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
) -> Result<u64, Unstored> {
    let mut transaction = pool.begin().await?;
    let query = "INSERT INTO session \
                 (id, agent, folder, running, title, state, model, last_message) \
                 VALUES (?, ?, ?, 1, ?, ?, ?, ?)";
    sqlx::query(query)
        .bind(&new.id.0)
        .bind(new.agent.stored())
        .bind(new.folder.as_os_str().as_bytes())
        .bind(&standing.title)
        .bind(standing.below.stored())
        .bind(&new.model)
        .bind(integer(standing.last_message))
        .execute(&mut *transaction)
        .await?;
    let events = [first];
    if let Some(id) = claim(&mut transaction, &new.id, &events).await? {
        return Err(Unstored::Attachment(id));
    }
    let number = insert(&mut transaction, &new.id, 0, &events).await?;
    transaction.commit().await?;
    Ok(number)
}

/// Stores events after the one with the number `before` and, if it has changed, their session.
/// Returns the number of the last event.
async fn insert_events(
    pool: &SqlitePool,
    session: &SessionId,
    before: u64,
    events: &[Event],
    changed: Option<(&Standing, bool)>,
) -> Result<u64, Unstored> {
    let mut transaction = pool.begin().await?;
    if let Some(id) = claim(&mut transaction, session, events).await? {
        return Err(Unstored::Attachment(id));
    }
    let number = insert(&mut transaction, session, before, events).await?;
    if let Some((standing, running)) = changed {
        let query = "UPDATE session SET title = ?, state = ?, resume = ?, taken = ?, \
                     last_message = ?, running = ? WHERE id = ?";
        sqlx::query(query)
            .bind(&standing.title)
            .bind(standing.below.stored())
            .bind(&standing.resume)
            .bind(integer(standing.taken))
            .bind(integer(standing.last_message))
            .bind(running)
            .bind(&session.0)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(number)
}

/// Adds `Interrupted` to every session that is still marked as running. Their host is gone, because
/// this one has the database to itself. Nothing is sent to an agent again, because it may have acted
/// on a message already.
pub(super) async fn interrupt_running(pool: &SqlitePool) -> sqlx::Result<()> {
    let mut transaction = pool.begin().await?;
    let query = "SELECT id, state, \
                 (SELECT COALESCE(MAX(number), 0) FROM event WHERE session = session.id) \
                 FROM session WHERE running";
    let running: Vec<(String, String, u64)> =
        sqlx::query_as(query).fetch_all(&mut *transaction).await?;
    for (id, state, last) in running {
        let mut standing = Standing::new(stored_state(&id, &state)?);
        standing.add(last + 1, &Event::Interrupted, now());
        sqlx::query("UPDATE session SET state = ?, running = 0 WHERE id = ?")
            .bind(standing.below.stored())
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
        let interrupted = [Event::Interrupted];
        insert(&mut transaction, &SessionId(id), last, &interrupted).await?;
    }
    transaction.commit().await
}

async fn insert(
    connection: &mut SqliteConnection,
    session: &SessionId,
    before: u64,
    events: &[Event],
) -> sqlx::Result<u64> {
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
                .push_bind(integer(*number))
                .push_bind(body)
                .push_bind(message);
        });
        query.build().execute(&mut *connection).await?;
    }
    Ok(rows.last().map_or(before, |(number, ..)| *number))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use evomix_protocol::{AgentKind, Why};

    use super::*;
    use crate::store::state::tests::asked;

    /// Stores a session with one message in this folder.
    async fn created(folder: &Path) -> Result<(Store, Journal), SendError> {
        let store = Store::open(&folder.join("sessions.db")).await?;
        let new = NewSession {
            id: SessionId("s".to_owned()),
            agent: AgentKind::Codex,
            folder: folder.to_owned(),
            model: None,
            message: MessageId("m".to_owned()),
            text: "Fix the login".to_owned(),
            attachments: Vec::new(),
        };
        let journal = Journal::create(&store, &new, Vec::new()).await?;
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
    async fn a_blocked_message_is_found_behind_a_long_answer()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (store, mut journal) = created(folder.path()).await?;
        let id = journal.session().clone();
        let session = "a".to_owned();
        journal.add(vec![Event::Ready { session }, Event::Taken { through: 1 }]);
        // One read of all events would return fewer.
        journal.add(vec![Event::Text("piece".to_owned()); 2_000]);
        let message = |text: &str| Message {
            id: MessageId(text.to_owned()),
            text: text.to_owned(),
            attachments: Vec::new(),
        };
        for text in ["a secret", "go on", "another secret"] {
            journal.message(message(text)).await?;
        }
        let blocked = |number| Event::Blocked {
            first: number,
            through: number,
            reason: "it is a secret".to_owned(),
        };
        journal.end(vec![blocked(2004), blocked(2006)]).await;

        let stored = store.session(&id).await?;
        let (_, waiting) = Journal::go_on(&store, stored, None, message("and on")).await?;

        let expected = [(2005, message("go on")), (2009, message("and on"))];
        assert_eq!(waiting, expected);
        Ok(())
    }

    #[tokio::test]
    async fn requests_keep_the_numbers_of_their_events_when_a_session_goes_on()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (store, mut journal) = created(folder.path()).await?;
        let id = journal.session().clone();
        journal.add(vec![Event::Text("piece".to_owned()), asked("a")]);
        assert!(journal.record().await);
        assert_eq!(store.sessions_after(0).await[0].requests, [3]);

        journal.end(vec![Event::Stopped]).await;
        assert!(store.sessions_after(0).await[0].requests.is_empty());
        let stored = store.session(&id).await?;
        let message = Message {
            id: MessageId("n".to_owned()),
            text: "go on".to_owned(),
            attachments: Vec::new(),
        };
        let (mut journal, _) = Journal::go_on(&store, stored, None, message).await?;
        journal.add(vec![asked("b")]);
        assert!(journal.record().await);

        assert_eq!(store.sessions_after(0).await[0].requests, [6]);
        let last = store.events_after(&id, 5).await?;
        assert!(
            matches!(&last[..], [entry] if entry.event == asked("b")),
            "{last:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_request_with_the_identifier_of_an_open_one_ends_that_first()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (store, mut journal) = created(folder.path()).await?;
        let over = |id: &str| Event::Withdrawn {
            id: id.to_owned(),
            why: Why::Over,
        };
        for (events, stored, open) in [
            (
                vec![asked("a"), asked("b"), asked("a")],
                vec![asked("a"), asked("b"), over("a"), asked("a")],
                [3, 5],
            ),
            (vec![asked("b")], vec![over("b"), asked("b")], [5, 7]),
        ] {
            let before = journal.number();
            journal.add(events);
            assert!(journal.record().await);

            let last = store.events_after(journal.session(), before).await?;
            let last: Vec<Event> = last.into_iter().map(|entry| entry.event).collect();
            assert_eq!(last, stored);
            assert_eq!(store.sessions_after(0).await[0].requests, open);
        }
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
