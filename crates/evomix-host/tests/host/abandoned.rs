//! A caller that stops waiting, as a `select!` loop does for a while, holds up nobody.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

use evomix_host::{Event, SessionId, Store};
use tokio::task::yield_now;
use tokio::time::{sleep, timeout};

use crate::TestResult;
use crate::startup::run_sql;
use crate::support::{STARTED, database, in_time, say, start_in, stored};

/// Polls once and leaves the future alone, as a `select!` loop does while another branch runs.
async fn poll_once<T>(mut future: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    poll_fn(move |context| Poll::Ready(future.as_mut().poll(context))).await
}

#[tokio::test]
async fn a_reader_that_looks_away_does_not_hold_up_an_agent() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let session = start_in(&store, None).await?;
    in_time(session.events_after(STARTED - 1)).await??;
    let mut read = pin!(store.events_after(session.id(), 0));
    // One poll makes the read take a connection, and then nothing goes on with it.
    assert!(poll_once(read.as_mut()).await.is_pending());

    timeout(Duration::from_secs(10), say(&session, "say hello"))
        .await
        .map_err(|_| "the reader held up the agent")??;
    Ok(())
}

#[tokio::test]
async fn reads_that_are_given_up_do_not_pile_up() -> TestResult {
    let data = tempfile::tempdir()?;
    let path = data.path().join("sessions.db");
    drop(database(data.path()).await?);
    // Long events, so that one page takes a while to read.
    let long = "INSERT INTO session (id, agent, folder, running) VALUES ('s', 'codex', x'2f', 0); \
                WITH RECURSIVE numbers(number) AS \
                (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < 1000) \
                INSERT INTO event (session, number, body) \
                SELECT 's', number, printf('{\"type\":\"text\",\"data\":\"%010000d\"}', number) \
                FROM numbers;";
    run_sql(&path, long).await?;
    let store = Store::open(&path).await?;
    let session = start_in(&store, None).await?;
    in_time(session.events_after(STARTED - 1)).await??;

    // As in a `select!` loop whose other branch wins before a read starts, or while it waits or runs.
    let history = SessionId("s".to_owned());
    for turns in (0..4).cycle().take(2000) {
        let mut read = pin!(store.events_after(&history, 0));
        let _ = poll_once(read.as_mut()).await;
        for _ in 0..turns {
            yield_now().await;
        }
    }

    timeout(Duration::from_secs(10), say(&session, "say hello"))
        .await
        .map_err(|_| "the reads that were given up held up the agent")??;
    Ok(())
}

#[tokio::test]
async fn a_start_that_is_left_alone_does_not_hold_up_an_agent() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let session = start_in(&store, None).await?;
    in_time(session.events_after(STARTED - 1)).await??;
    let mut starting = pin!(start_in(&store, None));

    while poll_once(starting.as_mut()).await.is_pending() {
        timeout(Duration::from_secs(10), say(&session, "say hello"))
            .await
            .map_err(|_| "the start held up the agent")??;
    }
    Ok(())
}

#[tokio::test]
async fn a_start_that_is_given_up_leaves_no_session_without_an_end() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    {
        let mut starting = pin!(start_in(&store, None));
        // Given up as soon as the session is recorded.
        while poll_once(starting.as_mut()).await.is_pending()
            && store.sessions_after(0).await.is_empty()
        {
            sleep(Duration::from_millis(1)).await;
        }
    }

    let session = store.sessions_after(0).await.remove(0).id;
    in_time(async {
        loop {
            let events = stored(&store, &session).await?;
            if events
                .last()
                .is_some_and(|entry| entry.event == Event::Stopped)
            {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?
}
