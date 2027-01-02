use std::path::Path;

use evomix_host::{Event, MessageId, SendError, Session, SessionEvent, Store, StoreError};

use crate::TestResult;
use crate::cleanup::{ask_for_process, assert_gone, is_running_with};
use crate::startup::run_sql;
use crate::support::{
    STARTED, agent_events, compared, database, history, in_time, ready, said, say, start, start_in,
    taken, text, until_waiting,
};

fn numbers(events: &[SessionEvent]) -> Vec<u64> {
    events.iter().map(|entry| entry.number).collect()
}

/// Runs a session to its end, so that the database is free again.
async fn a_finished_session(store: &Store) -> TestResult<Vec<SessionEvent>> {
    let session = start_in(store, None).await?;
    in_time(session.events_after(STARTED - 1)).await??;
    let number = send(&session, "first", "say something").await?;
    until_waiting(&session, number).await?;
    in_time(session.stop()).await?;
    history(&session).await
}

#[tokio::test]
async fn a_session_and_its_events_survive_a_restart() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let events = a_finished_session(&store).await?;
    drop(store);

    let store = database(data.path()).await?;
    let id = &store.sessions_after(0).await.sessions[0].id;
    assert_eq!(store.events_after(id, 0).await?, events);
    assert_eq!(store.events_after(id, 3).await?, events[3..]);
    assert_eq!(numbers(&events), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    let expected = [
        said("nothing"),
        ready("hello"),
        taken(1),
        Event::Waiting,
        said("say something"),
        taken(5),
        text("something"),
        Event::Waiting,
        text("bye"),
        Event::Stopped,
    ];
    assert_eq!(
        events.into_iter().map(compared).collect::<Vec<_>>(),
        expected
    );
    Ok(())
}

#[tokio::test]
async fn each_session_numbers_its_events_from_one() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;

    let first = a_finished_session(&store).await?;
    let second = a_finished_session(&store).await?;

    assert_eq!(numbers(&first), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    assert_eq!(numbers(&second), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    assert_eq!(store.sessions_after(0).await.sessions.len(), 2);
    Ok(())
}

/// Sends a message that the run takes.
async fn send(session: &Session, id: &str, text: &str) -> TestResult<u64> {
    let number = try_to_send(session, id, text).await?;
    Ok(number.ok_or("the run is over")?)
}

async fn try_to_send(session: &Session, id: &str, text: &str) -> Result<Option<u64>, SendError> {
    session.send(MessageId(id.to_owned()), text).await
}

fn messages(events: &[SessionEvent]) -> usize {
    let is_message = |entry: &&SessionEvent| matches!(entry.event, Event::Message { .. });
    events.iter().filter(is_message).count()
}

#[tokio::test]
async fn a_message_that_is_sent_twice_is_stored_and_answered_once() -> TestResult {
    let session = start(None).await?;

    let (first, second) = tokio::join!(
        send(&session, "one", "say one"),
        send(&session, "one", "say one")
    );
    let number = first?;
    assert_eq!(second?, number);
    until_waiting(&session, number).await?;
    assert_eq!(send(&session, "one", "say one").await?, number);
    let number = send(&session, "two", "say two").await?;
    until_waiting(&session, number).await?;

    in_time(session.stop()).await?;
    let answers = [
        ready("hello"),
        Event::Waiting,
        text("one"),
        Event::Waiting,
        text("two"),
        Event::Waiting,
        text("bye"),
        Event::Stopped,
    ];
    assert_eq!(agent_events(&session).await?, answers);
    assert_eq!(messages(&history(&session).await?), 3);
    Ok(())
}

#[tokio::test]
async fn an_identifier_cannot_name_a_second_message() -> TestResult {
    let session = start(None).await?;

    let number = send(&session, "one", "say one").await?;
    let result = try_to_send(&session, "one", "say two").await;
    assert!(
        matches!(result, Err(SendError::Reused { number: first }) if first == number),
        "{result:?}"
    );
    until_waiting(&session, number).await?;

    in_time(session.stop()).await?;
    assert!(!agent_events(&session).await?.contains(&text("two")));
    assert_eq!(messages(&history(&session).await?), 2);
    Ok(())
}

#[tokio::test]
async fn an_accepted_message_is_still_known_after_the_session() -> TestResult {
    let session = start(None).await?;
    let number = send(&session, "one", "say one").await?;
    in_time(session.stop()).await?;
    let events = history(&session).await?;

    assert_eq!(send(&session, "one", "say one").await?, number);
    let result = try_to_send(&session, "one", "say two").await;
    assert!(
        matches!(result, Err(SendError::Reused { .. })),
        "{result:?}"
    );
    let result = try_to_send(&session, "two", "say one").await?;
    assert_eq!(result, None);
    assert_eq!(history(&session).await?, events);
    Ok(())
}

#[tokio::test]
async fn a_slow_disk_does_not_cut_off_what_an_agent_left_behind() -> TestResult {
    let data = tempfile::tempdir()?;
    let path = data.path().join("sessions.db");
    let store = Store::open(&path).await?;
    // Every 256th event takes a while, so storing takes much longer than reading may.
    let slow = "CREATE TRIGGER slow AFTER INSERT ON event WHEN NEW.number % 256 = 0 \
                BEGIN SELECT count(*) FROM ( \
                    WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n \
                                            WHERE x < 1000000) \
                    SELECT x FROM n); END;";
    run_sql(&path, slow).await?;
    let session = start_in(&store, None).await?;

    say(&session, "write and leave").await?;

    let events = history(&session).await?;
    let texts = events.iter().map(|entry| &entry.event);
    let texts = texts.filter(|event| matches!(event, Event::Text(_)));
    assert_eq!(texts.count(), 2000);
    Ok(())
}

/// Makes the database refuse some events, as a full disk would.
pub async fn refuse_events(path: &Path, condition: &str) -> TestResult {
    let trigger = format!(
        "CREATE TRIGGER full BEFORE INSERT ON event WHEN {condition} \
         BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;"
    );
    run_sql(path, &trigger).await
}

/// The stored events that a reader gets, followed by the reason why there are no more.
async fn read_to_the_failure(session: &Session) -> TestResult<(Vec<SessionEvent>, StoreError)> {
    let mut events: Vec<SessionEvent> = Vec::new();
    loop {
        let last = events.last().map_or(0, |event| event.number);
        match in_time(session.events_after(last)).await? {
            Ok(more) if more.is_empty() => return Err("the session did not fail".into()),
            Ok(more) => events.extend(more),
            Err(failure) => return Ok((events, failure)),
        }
    }
}

#[tokio::test]
async fn a_message_that_cannot_be_stored_stops_the_session_and_says_why() -> TestResult {
    let data = tempfile::tempdir()?;
    let path = data.path().join("sessions.db");
    let store = Store::open(&path).await?;
    let session = start_in(&store, None).await?;
    let child = ask_for_process(&session, "start a child").await?;
    until_waiting(&session, 0).await?;
    refuse_events(&path, "NEW.body LIKE '{\"type\":\"message\"%'").await?;

    let result = try_to_send(&session, "two", "say two").await;
    let reason = "the disk is full";
    let Err(SendError::Store(failure)) = result else {
        panic!("{result:?}");
    };
    assert!(failure.to_string().contains(reason), "{failure}");
    assert_gone(&[child]).await?;
    let (events, failure) = read_to_the_failure(&session).await?;
    assert!(failure.to_string().contains(reason), "{failure}");
    let last = events.last().map(|entry| &entry.event);
    assert_eq!(last, Some(&Event::Waiting));
    Ok(())
}

#[tokio::test]
async fn an_answer_that_cannot_be_stored_stops_the_session_and_says_why() -> TestResult {
    let data = tempfile::tempdir()?;
    let path = data.path().join("sessions.db");
    let store = Store::open(&path).await?;
    let session = start_in(&store, None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    // The first answer is stored whole before the database starts to refuse.
    until_waiting(&session, 0).await?;
    refuse_events(
        &path,
        "NEW.body = '{\"type\":\"text\",\"data\":\"unstored\"}'",
    )
    .await?;

    let number = send(&session, "two", "say unstored").await?;
    let (events, failure) = read_to_the_failure(&session).await?;
    assert!(
        failure.to_string().contains("the disk is full"),
        "{failure}"
    );
    assert_eq!(events.last().map(|event| event.number), Some(number));
    assert_gone(&[agent]).await?;
    drop((session, store));

    let store = database(data.path()).await?;
    let session = store.sessions_after(0).await.sessions.remove(0).id;
    let events = store.events_after(&session, number).await?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, Event::Interrupted);
    Ok(())
}

#[tokio::test]
async fn a_session_that_cannot_be_recorded_does_not_start() -> TestResult {
    let at_once = "CREATE TRIGGER full BEFORE INSERT ON session \
                   BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    // Refuses only when the statement commits, as a full disk does.
    let at_commit = "CREATE TABLE wanted (id TEXT PRIMARY KEY); \
                     CREATE TABLE owed (id TEXT REFERENCES wanted DEFERRABLE INITIALLY DEFERRED); \
                     CREATE TRIGGER late AFTER INSERT ON session \
                     BEGIN INSERT INTO owed VALUES (NEW.id); END;";
    for (statements, reason) in [(at_once, "the disk is full"), (at_commit, "FOREIGN KEY")] {
        let data = tempfile::tempdir()?;
        let path = data.path().join("sessions.db");
        let store = Store::open(&path).await?;
        run_sql(&path, statements).await?;
        let argument = data.path().display().to_string();

        let result = start_in(&store, Some(&argument)).await;

        let Err(error) = result else {
            return Err(format!("started, though {reason}").into());
        };
        assert!(error.to_string().contains(reason), "{error}");
        assert!(store.sessions_after(0).await.sessions.is_empty());
        assert!(!is_running_with(&argument).await?);
    }
    Ok(())
}
