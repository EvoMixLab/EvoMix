use std::fs;
use std::path::{Path, PathBuf};

use evomix_host::{Event, Store, StoreError};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Executor};
use tempfile::TempDir;

use crate::TestResult;

/// A folder for a database that does not exist yet.
fn folder() -> TestResult<(TempDir, PathBuf)> {
    let data = tempfile::tempdir()?;
    let path = data.path().join("sessions.db");
    Ok((data, path))
}

/// Runs statements in a database behind the back of the host, and moves them out of the log into
/// the database file.
pub async fn run_sql(path: &Path, statements: &str) -> TestResult {
    let mut connection: SqliteConnection =
        SqliteConnectOptions::new().filename(path).connect().await?;
    let statements = format!("{statements} PRAGMA wal_checkpoint(TRUNCATE);");
    connection.execute(AssertSqlSafe(statements)).await?;
    connection.close().await?;
    Ok(())
}

async fn refusal(path: &Path) -> TestResult<StoreError> {
    match Store::open(path).await {
        Ok(_) => Err("the database was opened".into()),
        Err(error) => Ok(error),
    }
}

/// A database with one session and more events than fit on a few pages.
async fn a_database_with_events(path: &Path) -> TestResult {
    drop(Store::open(path).await?);
    let events = "WITH RECURSIVE numbers(number) AS \
                  (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < 2000) \
                  INSERT INTO event (session, number, body) \
                  SELECT 's', number, printf('{\"type\":\"text\",\"data\":\"%0100d\"}', number) \
                  FROM numbers;";
    let session = "INSERT INTO session (id, agent, folder, running) VALUES ('s', 'a', x'2f', 0);";
    run_sql(path, &format!("{session} {events}")).await
}

#[tokio::test]
async fn a_session_that_was_cut_off_is_marked_once() -> TestResult {
    let (_data, path) = folder()?;
    drop(Store::open(&path).await?);
    let cut_off = "INSERT INTO session (id, agent, folder, running) VALUES ('s', 'a', x'2f', 1); \
                   INSERT INTO event (session, number, body) VALUES ('s', 1, '{\"type\":\"waiting\"}');";
    run_sql(&path, cut_off).await?;

    for _ in 0..2 {
        let store = Store::open(&path).await?;
        let session = store.sessions().await?.remove(0).id;
        let events = store.events_after(&session, 0).await?;
        let expected = [(1, Event::Waiting), (2, Event::Interrupted)];
        let found: Vec<_> = events
            .into_iter()
            .map(|event| (event.number, event.event))
            .collect();
        assert_eq!(found, expected);
    }
    Ok(())
}

#[tokio::test]
async fn a_second_host_is_refused_until_the_first_is_gone() -> TestResult {
    let (_data, path) = folder()?;
    let store = Store::open(&path).await?;

    let error = refusal(&path).await?;
    assert_eq!(error, StoreError::InUse { path: path.clone() });
    assert_eq!(
        error.to_string(),
        format!("{} is in use by another EvoMix", path.display())
    );
    drop(store);
    Store::open(&path).await?;
    Ok(())
}

#[tokio::test]
async fn a_file_that_is_not_a_database_is_refused_and_left_alone() -> TestResult {
    let (_data, path) = folder()?;
    let notes = "notes that somebody keeps under this name\n".repeat(200);
    fs::write(&path, &notes)?;

    let error = refusal(&path).await?;
    assert!(matches!(error, StoreError::Damaged { .. }), "{error}");
    let start = format!("{} is damaged: ", path.display());
    assert!(error.to_string().starts_with(&start), "{error}");
    assert_eq!(fs::read_to_string(&path)?, notes);
    Ok(())
}

#[tokio::test]
async fn a_database_with_a_broken_page_is_refused_and_left_alone() -> TestResult {
    let (_data, path) = folder()?;
    a_database_with_events(&path).await?;
    let mut bytes = fs::read(&path)?;
    assert!(bytes.len() > 20 * 4096, "{} bytes", bytes.len());
    bytes[10 * 4096..11 * 4096].fill(0xff);
    fs::write(&path, &bytes)?;

    let error = refusal(&path).await?;
    assert!(matches!(error, StoreError::Damaged { .. }), "{error}");
    assert!(fs::read(&path)? == bytes, "the file was changed");
    Ok(())
}

#[tokio::test]
async fn a_database_of_a_newer_version_is_refused_and_left_alone() -> TestResult {
    let (_data, path) = folder()?;
    a_database_with_events(&path).await?;
    let later = "INSERT INTO _sqlx_migrations \
                 (version, description, success, checksum, execution_time) \
                 VALUES (999, 'later', TRUE, x'00', 0);";
    run_sql(&path, later).await?;
    let bytes = fs::read(&path)?;

    let error = refusal(&path).await?;
    assert_eq!(error, StoreError::Newer { path: path.clone() });
    assert_eq!(
        error.to_string(),
        format!(
            "{} was written by a newer version of EvoMix",
            path.display()
        )
    );
    assert!(fs::read(&path)? == bytes, "the file was changed");
    Ok(())
}

/// Changing the journal mode writes to the file, so it has to wait until the file has passed.
#[tokio::test]
async fn a_database_without_a_write_ahead_log_is_refused_and_left_alone() -> TestResult {
    for damaged in [false, true] {
        let (_data, path) = folder()?;
        a_database_with_events(&path).await?;
        // As another tool may leave a copy.
        let later = "INSERT INTO _sqlx_migrations \
                     (version, description, success, checksum, execution_time) \
                     VALUES (999, 'later', TRUE, x'00', 0);";
        let newer = if damaged { "" } else { later };
        run_sql(&path, &format!("PRAGMA journal_mode = DELETE; {newer}")).await?;
        let mut bytes = fs::read(&path)?;
        if damaged {
            bytes[10 * 4096..11 * 4096].fill(0xff);
            fs::write(&path, &bytes)?;
        }

        refusal(&path).await?;
        assert!(
            fs::read(&path)? == bytes,
            "damaged={damaged}: the file was changed"
        );
    }
    Ok(())
}

#[tokio::test]
async fn an_event_that_cannot_be_read_is_not_skipped() -> TestResult {
    let (_data, path) = folder()?;
    a_database_with_events(&path).await?;
    let unknown = "UPDATE event SET body = '{\"type\":\"later\"}' WHERE number = 7;";
    run_sql(&path, unknown).await?;

    let store = Store::open(&path).await?;
    let session = store.sessions().await?.remove(0).id;
    let Err(error) = store.events_after(&session, 0).await else {
        panic!("an unknown event was skipped");
    };
    let text = error.to_string();
    assert!(
        text.contains("event 7 of session s cannot be read"),
        "{text}"
    );
    assert_eq!(store.events_after(&session, 7).await?.len(), 1993);
    Ok(())
}
