//! Each message reaches the agent once and in order, and an agent that cannot go on has to go.

use std::path::Path;

use evomix_host::{Event, Session, SessionState, Store};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use crate::TestResult;
use crate::scripted::Adapter;
use crate::support::{
    all_events, compared, database, history, in_time, new_session, program, ready, said, say,
    start_in, start_with, taken, text, until_waiting,
};

/// What the next agent of the only session begins with: the last message that it does not get again,
/// and the name of the conversation that it goes on with.
async fn next_start(data: &Path) -> TestResult<(u32, Option<String>)> {
    let options = SqliteConnectOptions::new().filename(data.join("sessions.db"));
    let mut connection = options.connect().await?;
    let session = sqlx::query_as("SELECT taken, resume FROM session");
    let next = session.fetch_one(&mut connection).await?;
    connection.close().await?;
    Ok(next)
}

async fn assert_that_a_second_message_is_answered_once<const WHILE_WORKING: bool>() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let file = data.path().join("go on");
    let first = format!("wait for {}", file.display());
    let agent = Adapter::<WHILE_WORKING>::default();
    let new = new_session(&first);
    let session = Session::start(agent, &program().await?, &new, None, &store).await?;
    in_time(session.events_after(3)).await??;

    let number = say(&session, "say something").await?;
    std::fs::write(&file, "")?;
    until_waiting(&session, number).await?;
    in_time(session.stop()).await?;

    let expected = [
        said(first),
        ready("hello"),
        taken(1),
        text("waiting for a file"),
        said("say something"),
        taken(5),
        text("something"),
        Event::Waiting,
        text("bye"),
        Event::Stopped,
    ];
    let events: Vec<_> = history(&session).await?.into_iter().map(compared).collect();
    assert_eq!(events, expected);
    assert_eq!(
        next_start(data.path()).await?,
        (5, Some("hello".to_owned()))
    );
    Ok(())
}

#[tokio::test]
async fn an_agent_gets_a_message_while_it_works() -> TestResult {
    assert_that_a_second_message_is_answered_once::<true>().await
}

#[tokio::test]
async fn an_agent_gets_a_message_when_it_has_dealt_with_the_one_before() -> TestResult {
    assert_that_a_second_message_is_answered_once::<false>().await
}

/// The state of the only session, whose agent is gone.
async fn state(store: &Store) -> SessionState {
    let summary = store.sessions_after(0).await.sessions.remove(0);
    assert!(!summary.running);
    summary.state
}

#[tokio::test]
async fn an_agent_whose_first_turn_fails_has_to_go() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let session = start_with(&store, "fail the turn").await?;

    let expected = [
        said("fail the turn"),
        ready("hello"),
        Event::Failed("out of credit".to_owned()),
        Event::Waiting,
        Event::Stopped,
    ];
    assert_eq!(all_events(&session).await?, expected);
    assert_eq!(state(&store).await, SessionState::Failed);
    // The next agent gets the message again, because this one has not answered it.
    assert_eq!(next_start(data.path()).await?, (0, None));
    assert!(say(&session, "say something").await.is_err());
    Ok(())
}

#[tokio::test]
async fn an_agent_that_cannot_open_its_session_has_to_go() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let session = start_in(&store, Some("lost")).await?;

    let expected = [
        said("nothing"),
        Event::Failed("there is no such session".to_owned()),
        Event::Waiting,
        Event::Stopped,
    ];
    assert_eq!(all_events(&session).await?, expected);
    assert_eq!(state(&store).await, SessionState::Failed);
    assert_eq!(next_start(data.path()).await?, (0, None));
    Ok(())
}

#[tokio::test]
async fn an_agent_that_needs_a_new_start_has_to_go_after_its_turn() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let session = start_with(&store, "ask for a new start").await?;

    let expected = [
        said("ask for a new start"),
        ready("hello"),
        text("done"),
        Event::Waiting,
        Event::Stopped,
    ];
    assert_eq!(all_events(&session).await?, expected);
    assert_eq!(state(&store).await, SessionState::Finished);
    assert_eq!(
        next_start(data.path()).await?,
        (1, Some("hello".to_owned()))
    );
    Ok(())
}
