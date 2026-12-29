use std::fs::{File, TryLockError};
use std::path::Path;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};

use super::StoreError;

/// Keeps other hosts away from a database until it is dropped.
#[derive(Debug)]
pub(super) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Closing alone is not enough, because a program that is starting holds a copy of the
        // descriptor for a moment.
        let _ = self.0.unlock();
    }
}

/// Locks a file next to the database, so that only one host uses it. The system lets go when the
/// host is gone, however that happens.
pub(super) async fn lock(path: &Path) -> Result<Lock, StoreError> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = tokio::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)
        .await
        .map_err(|error| StoreError::failed(path, error))?
        .into_std()
        .await;
    match file.try_lock() {
        Ok(()) => Ok(Lock(file)),
        Err(TryLockError::WouldBlock) => Err(StoreError::InUse {
            path: path.to_owned(),
        }),
        Err(TryLockError::Error(error)) => Err(StoreError::failed(path, error)),
    }
}

/// Opens the database, refuses it if it cannot be trusted, and brings its tables up to date. It is
/// never replaced or deleted.
pub(super) async fn database(path: &Path) -> Result<SqlitePool, StoreError> {
    let pool = connect(path)
        .await
        .map_err(|error| StoreError::from_sqlite(path, error))?;
    match prepare(&pool, path).await {
        Ok(()) => Ok(pool),
        Err(error) => {
            // So that nothing of a refused file is still open when the caller learns of it.
            pool.close().await;
            Err(error)
        }
    }
}

async fn prepare(pool: &SqlitePool, path: &Path) -> Result<(), StoreError> {
    // This reads the whole database, which takes about 0.1 s for a million events.
    let problem: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(pool)
        .await
        .map_err(|error| StoreError::from_sqlite(path, error))?;
    if problem != "ok" {
        return Err(StoreError::Damaged {
            path: path.to_owned(),
            reason: problem,
        });
    }
    sqlx::migrate!()
        .run(pool)
        .await
        .map_err(|error| StoreError::from_migration(path, error))?;
    // Only now, because changing the journal mode writes to the file.
    write_ahead_log(pool, path).await
}

/// SQLite keeps the old journal mode without an error when it cannot change it.
async fn write_ahead_log(pool: &SqlitePool, path: &Path) -> Result<(), StoreError> {
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode = WAL")
        .fetch_one(pool)
        .await
        .map_err(|error| StoreError::from_sqlite(path, error))?;
    if mode == "wal" {
        Ok(())
    } else {
        let reason = format!("it cannot use a write-ahead log, only the journal mode {mode}");
        Err(StoreError::failed(path, reason))
    }
}

async fn connect(path: &Path) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .synchronous(SqliteSynchronous::Full)
        // Without this, macOS keeps the last commits in the drive's cache, where a power cut loses
        // them.
        .pragma("fullfsync", "ON");
    // One connection, so that commits wait for each other and no session can lock out another.
    SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_commit_reaches_the_drive() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let pool = database(&folder.path().join("sessions.db")).await?;
        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await?;
        let synchronous: i64 = sqlx::query_scalar("PRAGMA synchronous")
            .fetch_one(&pool)
            .await?;
        let fullfsync: i64 = sqlx::query_scalar("PRAGMA fullfsync")
            .fetch_one(&pool)
            .await?;

        // 2 is FULL.
        assert_eq!((journal.as_str(), synchronous, fullfsync), ("wal", 2, 1));
        Ok(())
    }

    #[tokio::test]
    async fn a_copy_of_the_descriptor_does_not_keep_the_lock()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sessions.db");
        let held = lock(&path).await?;
        // A program that is starting has a copy of every descriptor until it runs.
        let _copy = held.0.try_clone()?;

        drop(held);

        lock(&path).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_database_that_cannot_use_a_write_ahead_log_is_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sessions.db");
        // This way of locking has no shared memory, which a write-ahead log needs.
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .vfs("unix-dotfile");
        let pool = SqlitePoolOptions::new().connect_with(options).await?;

        let result = write_ahead_log(&pool, &path).await;

        assert!(
            matches!(result, Err(StoreError::Failed { .. })),
            "{result:?}"
        );
        Ok(())
    }
}
