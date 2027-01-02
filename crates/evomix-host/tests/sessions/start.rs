//! How a session begins, and that nothing happens twice.

use std::future::poll_fn;
use std::path::Path;
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

use evomix_host::{Event, MessageId, NewSession, SendError, SessionState, StartError, StoreError};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{
    Computer, events_until, in_time, opened, said, send, taken, text, until, until_event,
};

#[tokio::test]
async fn an_agent_answers_the_first_message() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say hi");

    host.start(new.clone()).await?;

    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let session = computer.first_thread()?;
    let expected = [
        said("say hi"),
        Event::Ready { session },
        taken(1),
        text("hi"),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!(computer.opened()?, [opened(None)]);
    Ok(())
}

#[tokio::test]
async fn the_same_start_twice_starts_one_agent() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say hi");

    let (first, second) = tokio::join!(host.start(new.clone()), host.start(new.clone()));
    first?;
    second?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    host.start(new.clone()).await?;

    let after = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(after, events);
    assert_eq!(host.sessions_after(0).await.sessions.len(), 1);
    assert_eq!(computer.starts()?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn an_identifier_belongs_to_one_message() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say hi");
    host.start(new.clone()).await?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;

    for other in [
        NewSession {
            text: "say ho".to_owned(),
            ..new.clone()
        },
        NewSession {
            message: MessageId("another".to_owned()),
            ..new.clone()
        },
    ] {
        let result = host.start(other).await;
        assert!(matches!(result, Err(StartError::Reused)), "{result:?}");
    }
    let result = send(&host, &new.id, "s", "say ho").await?;
    assert!(
        matches!(result, Err(SendError::Reused { number: 1 })),
        "{result:?}"
    );
    assert_eq!(send(&host, &new.id, "s", "say hi").await??, 1);
    // The agent is gone, and the host still knows. Another one knows it, too.
    host.stop(&new.id).await;
    assert_eq!(send(&host, &new.id, "s", "say hi").await??, 1);
    host.close().await;
    let host = computer.host().await?;
    assert_eq!(send(&host, &new.id, "s", "say hi").await??, 1);

    let after = events_until(&host, &new.id, SessionState::Finished, false).await?;
    assert_eq!(after, [&events[..], &[Event::Stopped]].concat());
    Ok(())
}

/// Polls once and leaves the future alone, as a `select!` loop does while another branch runs.
pub async fn poll_once<T>(mut future: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    poll_fn(move |context| Poll::Ready(future.as_mut().poll(context))).await
}

#[tokio::test]
async fn what_a_caller_gives_up_is_done_all_the_same() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");

    assert!(poll_once(pin!(host.start(new.clone()))).await.is_pending());
    until(&host, &new.id, SessionState::Finished, true).await?;
    let id = MessageId("2".to_owned());
    let sent = poll_once(pin!(host.send(&new.id, id, "say two", &[]))).await;

    assert!(sent.is_pending());
    until_event(&host, &new.id, &text("two")).await?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let second = [said("say two"), taken(6), text("two"), Event::Waiting];
    assert_eq!(events[5..], second);
    Ok(())
}

#[tokio::test]
async fn a_start_that_is_left_alone_holds_up_nobody() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let first = computer.session("1", "say one");
    host.start(first.clone()).await?;
    until(&host, &first.id, SessionState::Finished, true).await?;
    let mut starting = pin!(host.start(computer.session("2", "say one")));

    let mut messages = 0;
    while poll_once(starting.as_mut()).await.is_pending() {
        messages += 1;
        send(&host, &first.id, &format!("m{messages}"), "say more").await??;
    }

    assert!(messages > 0, "it did not wait");
    Ok(())
}

#[tokio::test]
async fn a_text_that_is_too_long_is_not_stored() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    // The first character has two bytes, so that only characters can count. With many of them, the
    // stand-in needs half a minute.
    let longest = format!("é{}", "x".repeat((1 << 20) - 1));
    let too_long = format!("{longest}x");

    let result = host.start(computer.session("s", &too_long)).await;
    assert!(matches!(result, Err(StartError::TooLong)), "{result:?}");
    assert_eq!(host.sessions_after(0).await.sessions, []);

    let new = computer.session("s", &longest);
    host.start(new.clone()).await?;
    events_until(&host, &new.id, SessionState::Finished, true).await?;
    let result = send(&host, &new.id, "2", &too_long).await?;
    assert!(matches!(result, Err(SendError::TooLong)), "{result:?}");
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(events.last(), Some(&Event::Waiting));
    Ok(())
}

#[tokio::test]
async fn a_message_needs_a_session() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let session = computer.session("s", "").id;

    let result = send(&host, &session, "1", "say hi").await?;

    let is_gone = matches!(result, Err(SendError::Store(StoreError::Gone)));
    assert!(is_gone, "{result:?}");
    Ok(())
}

/// Where the app that is killed finds its computer.
const COMPUTER: &str = "EVOMIX_TEST_COMPUTER";

#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_that_starts_a_session() -> TestResult {
    let folder = std::env::var_os(COMPUTER).ok_or("there is no computer")?;
    let computer = Computer::of(folder.into());
    let host = computer.host().await?;
    host.start(computer.session("s", "wait")).await?;
    std::future::pending().await
}

/// Whether a session is stored already. This does not wait for the host.
async fn has_session(database: &Path) -> TestResult<bool> {
    let options = SqliteConnectOptions::new().filename(database);
    let mut connection = options.connect().await?;
    let query = sqlx::query_scalar("SELECT COUNT(*) FROM session");
    let sessions: u32 = query.fetch_one(&mut connection).await?;
    connection.close().await?;
    Ok(sessions > 0)
}

#[tokio::test]
async fn a_start_that_was_stored_before_a_crash_is_known_afterwards() -> TestResult {
    let computer = Computer::new(&[])?;
    computer.trusting_host().await?.close().await;
    let mut app = Command::new(std::env::current_exe()?)
        .args(["start::an_app_that_starts_a_session", "--exact"])
        .args(["--ignored", "--nocapture"])
        .env(COMPUTER, &computer.folder)
        .kill_on_drop(true)
        .spawn()?;
    in_time(async {
        while !has_session(&computer.data().join("sessions.db")).await? {
            sleep(Duration::from_millis(1)).await;
        }
        TestResult::Ok(())
    })
    .await??;
    app.kill().await?;

    let host = computer.host().await?;
    let new = computer.session("s", "wait");
    host.start(new.clone()).await?;

    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    assert_eq!(events[0], said("wait"));
    assert_eq!(events.last(), Some(&Event::Interrupted));
    assert!(!events[1..].contains(&said("wait")), "{events:?}");
    Ok(())
}
