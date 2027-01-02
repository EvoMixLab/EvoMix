mod answers;
mod titles;

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};
use tempfile::TempDir;
use tokio::time::timeout;

use super::*;
use crate::store::Journal;
use crate::{AgentKind, Choices, Event, MessageId, NewSession};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

async fn open(folder: &TempDir) -> Result<Host, StoreError> {
    Host::open(&folder.path().join("sessions.db"), Path::new("/bin/sh")).await
}

fn session() -> SessionId {
    SessionId("s".to_owned())
}

/// Stores a session with one message. No agent runs in it.
async fn journal(host: &Host) -> Result<Journal, SendError> {
    journal_with(host, "Fix the login").await
}

async fn journal_with(host: &Host, text: &str) -> Result<Journal, SendError> {
    let new = NewSession {
        id: session(),
        agent: AgentKind::Codex,
        folder: "/code".into(),
        choices: Choices::default(),
        message: MessageId("m".to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    };
    Journal::create(&host.store, &new, Vec::new()).await
}

fn waiting(number: u64) -> SessionEvent {
    let event = Event::Waiting;
    SessionEvent { number, event }
}

/// Fails when nothing ends the waiting.
async fn in_time<T>(work: impl Future<Output = T>) -> TestResult<T> {
    Ok(timeout(Duration::from_secs(10), work).await?)
}

/// Fails if this is not waiting for something. From then on it only goes on when the test does.
async fn assert_waits<T: std::fmt::Debug>(work: Pin<&mut impl Future<Output = T>>) {
    let early = timeout(Duration::from_millis(100), work).await;
    assert!(early.is_err(), "{early:?}");
}

#[tokio::test]
async fn events_are_waited_for_also_while_no_agent_runs() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let session = session();

    let mut read = pin!(host.events_after(&session, 0));
    assert_waits(read.as_mut()).await;
    let mut journal = journal(&host).await?;
    assert_eq!(in_time(read).await??.len(), 1);

    let mut read = pin!(host.events_after(&session, 1));
    assert_waits(read.as_mut()).await;
    journal.add(vec![Event::Waiting, Event::Waiting]);
    journal.record().await;
    assert_eq!(in_time(read).await??, [waiting(2), waiting(3)]);

    journal.end(vec![Event::Waiting]).await;
    let events = in_time(host.events_after(&session, 3)).await??;
    assert_eq!(events, [waiting(4)]);
    assert_waits(pin!(host.events_after(&session, 4))).await;
    Ok(())
}

/// Makes every later write of an event fail.
async fn fill_the_disk(folder: &TempDir) -> TestResult {
    let database = SqliteConnectOptions::new().filename(folder.path().join("sessions.db"));
    let mut connection = database.connect().await?;
    let full = "CREATE TRIGGER full BEFORE INSERT ON event \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    sqlx::raw_sql(full).execute(&mut connection).await?;
    connection.close().await?;
    Ok(())
}

#[tokio::test]
async fn a_failed_write_follows_the_last_event_as_an_error() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let session = session();
    let mut journal = journal(&host).await?;
    let mut read = pin!(host.events_after(&session, 1));
    assert_waits(read.as_mut()).await;

    journal.add(vec![Event::Waiting]);
    journal.record().await;
    fill_the_disk(&folder).await?;
    journal.add(vec![Event::Waiting]);
    journal.record().await;

    assert_eq!(in_time(read).await??, [waiting(2)]);
    let failure = in_time(host.events_after(&session, 2)).await?;
    let failure = failure.err().ok_or("nothing has failed")?;
    assert!(matches!(failure, StoreError::Unsaved(_)), "{failure:?}");
    assert!(
        failure.to_string().contains("the disk is full"),
        "{failure}"
    );
    journal.end(vec![Event::Waiting]).await;
    let again = in_time(host.events_after(&session, 2)).await?;
    assert_eq!(again, Err(failure));
    Ok(())
}

#[tokio::test]
async fn a_closed_host_lets_the_next_one_open() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let clone = host.clone();
    journal(&host).await?.end(vec![Event::Waiting]).await;
    let in_use = |result| matches!(result, Err(StoreError::InUse { .. }));
    assert!(in_use(open(&folder).await));

    host.close().await;
    let next = open(&folder).await?;

    assert!(clone.event(&session(), 1).await.is_err());
    // The end of the old one takes nothing away from the new one.
    drop((host, clone));
    assert!(in_use(open(&folder).await));
    // Nothing has been written since it was opened.
    let events = in_time(next.events_after(&session(), 1)).await??;
    assert_eq!(events, [waiting(2)]);
    assert_eq!(next.events_before(&session(), 2).await?.len(), 1);
    assert_eq!(next.event(&session(), 2).await?, Some(waiting(2)));
    Ok(())
}
