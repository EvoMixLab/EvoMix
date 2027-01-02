//! What the host knows about its sessions without reading their events.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use evomix_host::{
    AgentKind, Choices, Event, Mode, NewSession, Session, SessionId, SessionState, SessionSummary,
    Store, StoreError, Uses,
};
use sqlx::migrate::Migrator;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};
use tokio::time::timeout;

use crate::cleanup::{ask_for_process, kill};
use crate::pages::opened_after;
use crate::scripted::Scripted;
use crate::startup::run_sql;
use crate::storage::refuse_events;
use crate::support::{
    database, in_time, new_session, program, say, start_in, start_with, stored, until_waiting,
};
use crate::{TestResult, programs};

fn now() -> TestResult<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(since.as_millis().try_into()?)
}

fn chosen() -> Choices {
    Choices {
        mode: Some(Mode::Plan),
        model: Some("m1".to_owned()),
        effort: Some("high".to_owned()),
    }
}

/// Waits until the list shows this session in this state, with or without its agent.
async fn until(
    store: &Store,
    session: &SessionId,
    state: SessionState,
    running: bool,
) -> TestResult<SessionSummary> {
    let search = async {
        let mut revision = 0;
        loop {
            for summary in store.sessions_after(revision).await {
                revision = revision.max(summary.revision);
                if summary.id == *session && (summary.state, summary.running) == (state, running) {
                    return summary;
                }
            }
        }
    };
    in_time(search).await
}

#[tokio::test]
async fn a_new_session_is_in_the_list_with_its_first_message() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    assert_eq!(store.sessions_after(0).await, []);
    let new = NewSession {
        agent: AgentKind::ClaudeCode,
        choices: chosen(),
        ..new_session("hang")
    };
    let before = now()?;

    let agent = Scripted::default();
    let _session = Session::start(agent, &program().await?, &new, None, &store).await?;

    let listed = in_time(store.sessions_after(1)).await?;
    let last_message = listed[0].last_message;
    assert!((before..=now()?).contains(&last_message), "{last_message}");
    let expected = SessionSummary {
        id: new.id,
        title: "hang".to_owned(),
        automatic_title: "hang".to_owned(),
        state: SessionState::Working,
        running: true,
        agent: AgentKind::ClaudeCode,
        choices: chosen(),
        uses: Uses::default(),
        choice_waits: false,
        folder: programs().display().to_string(),
        last_message,
        requests: Vec::new(),
        waits_since: None,
        revision: 2,
    };
    assert_eq!(listed, [expected]);
    Ok(())
}

#[tokio::test]
async fn the_list_tells_only_what_has_changed() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let (first, second) = (start_in(&store, None).await?, start_in(&store, None).await?);
    let mut revision = 0;
    for session in [&first, &second] {
        let summary = until(&store, session.id(), SessionState::Finished, true).await?;
        revision = revision.max(summary.revision);
    }
    let nothing = timeout(Duration::ZERO, store.sessions_after(revision)).await;
    assert!(nothing.is_err(), "{nothing:?}");

    let number = say(&first, "say hi").await?;
    until_waiting(&first, number).await?;

    let changed = store.sessions_after(revision).await;
    let ids: Vec<_> = changed.iter().map(|summary| &summary.id).collect();
    assert_eq!(ids, [first.id()]);
    // The message and the end of the answer. The list shows nothing of the text in between.
    assert_eq!(changed[0].revision, revision + 2);
    Ok(())
}

#[tokio::test]
async fn the_list_is_the_same_after_a_restart() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let finished = start_in(&store, None).await?;
    let agent = ask_for_process(&finished, "give your number").await?;
    until_waiting(&finished, 0).await?;
    // An agent that goes while it only waits leaves a finished session.
    kill(agent).await?;
    until(&store, finished.id(), SessionState::Finished, false).await?;
    let stopped = start_in(&store, None).await?;
    ask_for_process(&stopped, "hang").await?;
    in_time(stopped.stop()).await?;
    until(&store, stopped.id(), SessionState::Stopped, false).await?;
    let new = NewSession {
        agent: AgentKind::ClaudeCode,
        choices: chosen(),
        ..new_session("fail")
    };
    let agent = Scripted::default();
    let failed = Session::start(agent, &program().await?, &new, None, &store).await?;
    until(&store, failed.id(), SessionState::Failed, false).await?;

    let before = store.sessions_after(0).await;
    let id = finished.id().clone();
    let events = stored(&store, &id).await?;
    drop((finished, stopped, failed, store));

    let store = database(data.path()).await?;
    assert_eq!(stored(&store, &id).await?, events, "it was not cut off");
    let before = before.into_iter().map(|summary| SessionSummary {
        revision: 1,
        ..summary
    });
    assert_eq!(store.sessions_after(0).await, before.collect::<Vec<_>>());
    Ok(())
}

#[tokio::test]
async fn a_failed_write_shows_the_session_as_failed() -> TestResult {
    // The session is at work only if its message was stored.
    for (unstored, after_a_restart) in [
        ("text", SessionState::Failed),
        ("message", SessionState::Finished),
    ] {
        let data = tempfile::tempdir()?;
        let store = database(data.path()).await?;
        let session = start_with(&store, "ask after the turn").await?;
        let id = session.id().clone();
        until(&store, &id, SessionState::NeedsAnswer, true).await?;
        let unstored = format!("NEW.body LIKE '{{\"type\":\"{unstored}\"%'");
        refuse_events(&data.path().join("sessions.db"), &unstored).await?;

        let _ = say(&session, "say something").await;

        let failed = until(&store, &id, SessionState::Failed, false).await?;
        assert_eq!((failed.requests, failed.waits_since), (Vec::new(), None));
        drop((session, store));
        let store = database(data.path()).await?;
        assert_eq!(
            store.sessions_after(0).await[0].state,
            after_a_restart,
            "{unstored}"
        );
    }
    Ok(())
}

/// A crash loses the open requests, so the database must not say that a session needs an answer.
#[tokio::test]
async fn the_database_keeps_the_state_below_a_request() -> TestResult {
    for (message, kept, after_stop) in [
        ("ask in the turn", "working", SessionState::Stopped),
        ("ask after the turn", "finished", SessionState::Finished),
    ] {
        let data = tempfile::tempdir()?;
        let store = database(data.path()).await?;
        let before = now()?;
        let session = start_with(&store, message).await?;

        let asking = until(&store, session.id(), SessionState::NeedsAnswer, true).await?;
        let mut events = stored(&store, session.id()).await?.into_iter();
        let asked = events.find(|entry| matches!(entry.event, Event::Asked { .. }));
        assert_eq!(asking.requests, [asked.ok_or("nothing was asked")?.number]);
        let since = asking.waits_since.ok_or("nobody waits")?;
        assert!((before..=now()?).contains(&since), "{since}");
        let options = SqliteConnectOptions::new().filename(data.path().join("sessions.db"));
        let state = sqlx::query_scalar("SELECT state FROM session");
        let state: String = state.fetch_one(&mut options.connect().await?).await?;
        assert_eq!(state, kept, "{message}");

        in_time(session.stop()).await?;
        let stopped = until(&store, session.id(), after_stop, false).await?;
        assert_eq!((stopped.requests, stopped.waits_since), (Vec::new(), None));
    }
    Ok(())
}

#[tokio::test]
async fn debug_output_does_not_show_a_title() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let _session = start_with(&store, "say secret words").await?;

    let shown = format!("{store:?}");
    assert!(!shown.contains("secret"), "{shown}");
    Ok(())
}

#[tokio::test]
async fn a_database_from_before_the_list_opens() -> TestResult {
    let data = tempfile::tempdir()?;
    let migrations = tempfile::tempdir()?;
    let first = "migrations/0001_sessions.sql";
    let first = Path::new(env!("CARGO_MANIFEST_DIR")).join(first);
    fs::copy(first, migrations.path().join("0001_sessions.sql"))?;
    let path = data.path().join("sessions.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let mut connection = options.create_if_missing(true).connect().await?;
    let migrator = Migrator::new(migrations.path()).await?;
    migrator.run(&mut connection).await?;
    connection.close().await?;
    let session = "INSERT INTO session (id, agent, folder, running) VALUES ('s', 'codex', x'2f', 0); \
                   INSERT INTO event (session, number, body) VALUES ('s', 1, '{\"type\":\"waiting\"}');";
    run_sql(&path, session).await?;

    let store = Store::open(&path).await?;

    let expected = SessionSummary {
        id: SessionId("s".to_owned()),
        title: String::new(),
        automatic_title: String::new(),
        state: SessionState::Finished,
        running: false,
        agent: AgentKind::Codex,
        choices: Choices::default(),
        uses: Uses::default(),
        choice_waits: false,
        folder: "/".to_owned(),
        last_message: 0,
        requests: Vec::new(),
        waits_since: None,
        revision: 1,
    };
    assert_eq!(
        store.sessions_after(0).await,
        std::slice::from_ref(&expected)
    );
    assert_eq!(stored(&store, &expected.id).await?.len(), 1);
    // The table of attachments comes with the migrations that the store runs when it opens.
    let attachment = "INSERT INTO attachment (id, session, sent, body) VALUES ('a', 's', 0, '{}');";
    run_sql(&path, attachment).await?;
    Ok(())
}

#[tokio::test]
async fn a_session_that_was_cut_off_has_failed_only_if_it_was_working() -> TestResult {
    let data = tempfile::tempdir()?;
    let cut_off = "INSERT INTO session (id, agent, folder, running, state) VALUES \
                   ('a', 'codex', x'2f', 1, 'working'), ('b', 'codex', x'2f', 1, 'finished'), \
                   ('c', 'codex', x'2f', 0, 'working');";
    let store = opened_after(data.path(), cut_off).await?;

    let sessions = store.sessions_after(0).await;
    let states: Vec<_> = sessions.iter().map(|summary| summary.state).collect();
    let expected = [
        SessionState::Failed,
        SessionState::Finished,
        SessionState::Working,
    ];
    assert_eq!(states, expected);
    Ok(())
}

#[tokio::test]
async fn a_name_that_is_not_known_is_an_error() -> TestResult {
    for (agent, state, mode, running, reason) in [
        ("later", "finished", "auto", 0, "the unknown agent later"),
        ("codex", "later", "auto", 0, "the unknown state later"),
        ("codex", "later", "auto", 1, "the unknown state later"),
        ("codex", "finished", "later", 0, "the unknown mode later"),
    ] {
        let reason = format!("session s has {reason}");
        let data = tempfile::tempdir()?;
        let path = data.path().join("sessions.db");
        drop(Store::open(&path).await?);
        let session = format!(
            "INSERT INTO session (id, agent, folder, running, state, mode) \
             VALUES ('s', '{agent}', x'2f', {running}, '{state}', '{mode}');"
        );
        run_sql(&path, &session).await?;

        let Err(error) = Store::open(&path).await else {
            return Err(format!("opened, though {reason}").into());
        };
        assert!(matches!(error, StoreError::Failed { .. }), "{error:?}");
        assert!(error.to_string().ends_with(&reason), "{error}");
    }
    Ok(())
}
