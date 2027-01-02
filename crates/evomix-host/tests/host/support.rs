use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use evomix_host::{
    AgentKind, Choices, Environment, Event, MessageId, NewSession, Program, Session, SessionEvent,
    SessionId, Store,
};
use tempfile::TempDir;
use tokio::time::timeout;

use crate::scripted::Scripted;
use crate::{TestResult, programs};

/// Fails a test that would otherwise wait forever.
pub async fn in_time<T>(work: impl Future<Output = T>) -> TestResult<T> {
    let result = timeout(Duration::from_secs(60), work).await;
    Ok(result.map_err(|_| "no result within a minute")?)
}

pub async fn program() -> TestResult<Program> {
    let path = format!("{}:/usr/bin:/bin", programs().display());
    let environment: Environment = [("PATH", path.as_str()), ("VERSION", "2.0.0")]
        .into_iter()
        .collect();
    Ok(Program::find::<Scripted>(environment).await?)
}

pub async fn database(folder: &Path) -> TestResult<Store> {
    Ok(Store::open(&folder.join("sessions.db")).await?)
}

/// The number of the last event before those that a test causes: the message `nothing` that every
/// session begins with, `Ready`, `Taken` and `Waiting`.
pub const STARTED: u64 = 4;

/// A session in the folder of the programs, with an identifier of its own.
pub fn new_session(text: &str) -> NewSession {
    let id = RandomState::new().build_hasher().finish();
    NewSession {
        id: SessionId(format!("{id:016x}")),
        agent: AgentKind::Codex,
        folder: programs(),
        choices: Choices::default(),
        message: MessageId("start".to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    }
}

/// Starts a session with this message, without waiting for its agent.
pub async fn start_with(store: &Store, text: &str) -> TestResult<Session> {
    let new = new_session(text);
    let agent = Scripted::default();
    Ok(Session::start(agent, &program().await?, &new, None, store).await?)
}

/// Starts a session, without waiting for its agent.
pub async fn start_in(store: &Store, resume: Option<&str>) -> TestResult<Session> {
    let new = new_session("nothing");
    let agent = Scripted::default();
    Ok(Session::start(agent, &program().await?, &new, resume, store).await?)
}

/// A session in a database of its own.
pub struct Started {
    session: Session,
    _folder: TempDir,
}

impl Deref for Started {
    type Target = Session;

    fn deref(&self) -> &Session {
        &self.session
    }
}

/// Returns once the agent waits, so that messages are stored after that event.
pub async fn start(resume: Option<&str>) -> TestResult<Started> {
    let folder = tempfile::tempdir()?;
    let session = start_in(&database(folder.path()).await?, resume).await?;
    in_time(session.events_after(STARTED - 1)).await??;
    Ok(Started {
        session,
        _folder: folder,
    })
}

/// Sends a message with an identifier of its own, and returns its number.
pub async fn say(session: &Session, message: &str) -> TestResult<u64> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let id = MessageId(LAST.fetch_add(1, Ordering::Relaxed).to_string());
    let number = in_time(session.send(id, message)).await??;
    Ok(number.ok_or("the run is over")?)
}

/// Waits until the agent has dealt with the message of this number and all others.
pub async fn until_waiting(session: &Session, message: u64) -> TestResult {
    let mut last = message;
    loop {
        let events = in_time(session.events_after(last)).await??;
        last = events.last().ok_or("the session is over")?.number;
        if events.iter().any(|entry| entry.event == Event::Waiting) {
            return Ok(());
        }
    }
}

pub fn text(text: impl Into<String>) -> Event {
    Event::Text(text.into())
}

pub fn ready(session: &str) -> Event {
    Event::Ready {
        session: session.to_owned(),
    }
}

pub fn taken(through: u64) -> Event {
    Event::Taken { through }
}

/// The end of a session that may have left programs behind.
pub fn something_left() -> Event {
    Event::Ended {
        status: "some programs that the agent started may still be running".to_owned(),
        errors: String::new(),
    }
}

/// A message as a test expects it. Its identifier differs from run to run, so it is left out.
pub fn said(text: impl Into<String>) -> Event {
    Event::Message {
        id: MessageId(String::new()),
        text: text.into(),
        attachments: Vec::new(),
    }
}

/// The event, without the identifier of a message.
pub fn compared(entry: SessionEvent) -> Event {
    match entry.event {
        Event::Message { text, .. } => said(text),
        event => event,
    }
}

/// The events as a test compares them. Every message is taken, so that is left out.
fn without_taken(events: Vec<SessionEvent>) -> impl Iterator<Item = Event> {
    let events = events.into_iter().map(compared);
    events.filter(|event| !matches!(event, Event::Taken { .. }))
}

/// Waits until there are as many events after this number as expected, and compares them.
pub async fn assert_events(session: &Session, mut after: u64, expected: &[Event]) -> TestResult {
    let mut events = Vec::new();
    while events.len() < expected.len() {
        let more = in_time(session.events_after(after)).await??;
        let Some(last) = more.last() else { break };
        after = last.number;
        events.extend(without_taken(more));
    }
    assert_eq!(events, expected);
    Ok(())
}

/// Every stored event of a session, page by page.
pub async fn stored(store: &Store, session: &SessionId) -> TestResult<Vec<SessionEvent>> {
    let mut events: Vec<SessionEvent> = Vec::new();
    loop {
        let last = events.last().map_or(0, |entry| entry.number);
        let more = store.events_after(session, last).await?;
        if more.is_empty() {
            return Ok(events);
        }
        events.extend(more);
    }
}

/// All stored events of a session that ends.
pub async fn history(session: &Session) -> TestResult<Vec<SessionEvent>> {
    let mut events: Vec<SessionEvent> = Vec::new();
    loop {
        let last = events.last().map_or(0, |entry| entry.number);
        let more = in_time(session.events_after(last)).await??;
        if more.is_empty() {
            return Ok(events);
        }
        events.extend(more);
    }
}

pub async fn all_events(session: &Session) -> TestResult<Vec<Event>> {
    Ok(without_taken(history(session).await?).collect())
}

/// What the agent of a session that ends did, without the messages that it got.
pub async fn agent_events(session: &Session) -> TestResult<Vec<Event>> {
    let events = all_events(session).await?.into_iter();
    Ok(events
        .filter(|event| !matches!(event, Event::Message { .. }))
        .collect())
}
