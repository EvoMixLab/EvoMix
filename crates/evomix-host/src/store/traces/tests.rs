//! What is left of deleted sessions in the files that EvoMix writes.

mod killed;

use std::fs;
use std::path::{Path, PathBuf};

use evomix_protocol::{SessionEvent, SessionSummary};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, raw_sql};

use super::*;
use crate::attachments::Attachments;
use crate::store::delete::tests::{Tried, begin, session, work};
use crate::{Event, Host};

/// With fewer, SQLite leaves nothing in gaps that could be found.
const SESSIONS: usize = 40;

/// How often an agent works in each session.
const TURNS: usize = 6;

fn database(folder: &Path) -> PathBuf {
    folder.join("sessions.db")
}

/// Everything in the session with this number has this word. No word is a part of another one.
fn word(number: usize) -> String {
    format!("word-{number:02}")
}

/// Every second session is deleted.
fn is_deleted(number: &usize) -> bool {
    number % 2 == 1
}

/// Each session as the list has it, with all of its events.
type Everything = Vec<(SessionSummary, Vec<SessionEvent>)>;

async fn everything(store: &Store) -> Tried<Everything> {
    let mut all = Vec::new();
    for summary in store.sessions_after(0).await.sessions {
        let events = store.events_after(&summary.id, 0).await?;
        all.push((summary, events));
    }
    Ok(all)
}

/// Writes sessions in turns, as agents that work at the same time do, and closes the database.
async fn write(folder: &Path) -> Tried {
    let store = Store::open(&database(folder)).await?;
    let mut journals = Vec::new();
    for number in 0..SESSIONS {
        let word = word(number);
        journals.push(begin(&store, &word, number).await?);
        let copy = folder.join(format!("attachments/{number:0>32}"));
        fs::create_dir_all(&copy)?;
        fs::write(copy.join(format!("{word}.png")), &word)?;
    }
    for turn in 0..TURNS {
        for (number, journal) in journals.iter_mut().enumerate() {
            journal.add(work(&word(number), turn));
            assert!(journal.record().await);
        }
    }
    for journal in journals {
        journal.end(vec![Event::Stopped]).await;
    }
    store.close().await;
    Ok(())
}

/// How often words of these sessions are in the files of this folder and in the names of the files.
fn traces(folder: &Path, gone: &[usize]) -> Tried<usize> {
    let mut words = 0;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            words += traces(&path, gone)?;
            continue;
        }
        let content = fs::read(&path)?;
        let text = [path.to_string_lossy(), String::from_utf8_lossy(&content)].concat();
        let words_of = |number: &usize| text.matches(&word(*number)).count();
        words += gone.iter().map(words_of).sum::<usize>();
    }
    Ok(words)
}

/// The next start leaves nothing of the sessions that are gone, and the others as they were.
async fn assert_clean_after_start(folder: &Path, before: Everything, gone: &[usize]) -> Tried {
    let host = Host::open(&database(folder), Path::new("/bin/sh")).await?;
    assert_eq!(host.traces(), None);
    assert_eq!(traces(folder, gone)?, 0, "while it is open");
    host.close().await;
    assert_eq!(traces(folder, gone)?, 0, "after it was closed");

    let store = Store::open(&database(folder)).await?;
    assert!(!store.has_traces().await?);
    let gone: Vec<_> = gone.iter().map(|number| session(&word(*number))).collect();
    let mut kept = before;
    kept.retain(|(summary, _)| !gone.contains(&summary.id));
    assert!(everything(&store).await? == kept, "a session has changed");
    let copies = fs::read_dir(folder.join("attachments"))?.count();
    assert_eq!(copies, kept.len());
    Ok(())
}

#[tokio::test]
async fn the_next_start_removes_every_piece_of_deleted_sessions() -> Tried {
    let folder = tempfile::tempdir()?;
    write(folder.path()).await?;
    let store = Store::open(&database(folder.path())).await?;
    let attachments = Attachments::open(&store).await?;
    let gone: Vec<_> = (0..SESSIONS).filter(is_deleted).collect();
    let (all, words) = (everything(&store).await?, traces(folder.path(), &gone)?);

    for number in &gone {
        store.delete(&session(&word(*number))).await?;
    }
    assert_eq!(attachments.clean().await, []);
    store.empty_log().await?;

    // Almost everything is gone at once. The rest shows that this test can find something.
    let left = traces(folder.path(), &gone)?;
    assert!((1..words / 100).contains(&left), "{left} of {words}");
    store.close().await;
    assert_clean_after_start(folder.path(), all, &gone).await
}

/// SQLite reports a log that it could not empty as a result and not as an error.
#[tokio::test]
async fn a_log_that_somebody_reads_keeps_the_mark() -> Tried {
    let folder = tempfile::tempdir()?;
    write(folder.path()).await?;
    let store = Store::open(&database(folder.path())).await?;
    assert!(!store.has_traces().await?);
    store.delete(&session(&word(1))).await?;
    assert!(store.has_traces().await?);

    let reader = SqliteConnectOptions::new().filename(database(folder.path()));
    let mut reader = reader.connect().await?;
    let read = "BEGIN; SELECT count(*) FROM session;";
    raw_sql(read).execute(&mut reader).await?;
    let hurry = raw_sql("PRAGMA busy_timeout = 0");
    hurry.execute(&store.pool).await?;
    let result = store.write_anew(0).await;
    assert!(
        matches!(&result, Err(TracesError::Store(StoreError::Failed { .. }))),
        "{result:?}"
    );
    assert!(store.has_traces().await?);

    reader.close().await?;
    store.write_anew(0).await?;
    assert!(!store.has_traces().await?);
    Ok(())
}
