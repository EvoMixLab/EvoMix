//! Reads parts of a long history.

use std::path::Path;

use evomix_host::{Event, SessionId, Store};

use crate::TestResult;
use crate::startup::run_sql;
use crate::support::database;

/// Opens a database in which these statements have run.
pub async fn opened_after(data: &Path, statements: &str) -> TestResult<Store> {
    drop(database(data).await?);
    run_sql(&data.join("sessions.db"), statements).await?;
    database(data).await
}

/// A statement that adds events with this text.
fn add_events(session: &str, count: u32, text: &str) -> String {
    format!(
        "INSERT INTO session (id, agent, folder, running) VALUES ('{session}', 'codex', x'2f', 0); \
         WITH RECURSIVE numbers(number) AS \
         (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < {count}) \
         INSERT INTO event (session, number, body) \
         SELECT '{session}', number, '{{\"type\":\"text\",\"data\":\"' || {text} || '\"}}' \
         FROM numbers;"
    )
}

#[tokio::test]
async fn events_before_a_number_come_in_order_and_stop_at_four_mebibytes() -> TestResult {
    let data = tempfile::tempdir()?;
    let of_mebibytes = |count: u32| format!("hex(zeroblob({}))", count * 512 * 1024);
    let statements = [
        add_events("short", 1_500, "number"),
        add_events("long", 5, &of_mebibytes(1)),
        add_events("longer", 2, &of_mebibytes(5)),
    ];
    let store = opened_after(data.path(), &statements.concat()).await?;

    for (session, number, expected) in [
        ("short", 1_501, 501..=1_500),
        ("short", u64::MAX, 501..=1_500),
        ("short", 501, 1..=500),
        ("long", 6, 2..=5),
        ("long", 2, 1..=1),
        ("longer", 3, 2..=2),
    ] {
        let id = SessionId(session.to_owned());
        let events = store.events_before(&id, number).await?;
        let numbers: Vec<_> = events.iter().map(|entry| entry.number).collect();
        assert_eq!(numbers, expected.collect::<Vec<_>>(), "{session} {number}");
    }
    let id = SessionId("short".to_owned());
    for number in [0, 1] {
        assert_eq!(store.events_before(&id, number).await?, []);
    }
    Ok(())
}

#[tokio::test]
async fn one_event_can_be_read() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = opened_after(data.path(), &add_events("s", 9, "number")).await?;
    let session = SessionId("s".to_owned());

    let event = store.event(&session, 7).await?;

    let expected = (7, Event::Text("7".to_owned()));
    assert_eq!(
        event.map(|entry| (entry.number, entry.event)),
        Some(expected)
    );
    assert_eq!(store.event(&session, 10).await?, None);
    Ok(())
}
