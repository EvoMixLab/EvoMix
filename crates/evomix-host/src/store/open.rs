use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};
use tokio::fs::OpenOptions;
use tokio::time::{Instant, sleep};

use super::StoreError;

/// A program that a killed host was starting holds a copy of its lock until it runs.
const LOCK_WAIT: Duration = Duration::from_secs(1);

/// SQLite closes a dropped database on a thread of its own, and a slow disk can hold it up there
/// while the next host already opens the file. The pool gives up after 30 seconds, and then it does
/// not say that the file is locked.
const BUSY_WAIT: Duration = Duration::from_secs(20);

/// Keeps other hosts away from a database until it is released or dropped.
#[derive(Debug)]
pub(super) struct Lock(File);

impl Lock {
    pub fn release(&self) {
        // Closing the file is not enough, because a program that is starting holds a copy of the
        // descriptor for a moment.
        let _ = self.0.unlock();
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.release();
    }
}

/// Locks a file next to the database, so that only one host uses it. The system lets go when the
/// host is gone, however that happens. A missing database is created first.
pub(super) async fn lock(path: &Path) -> Result<Lock, StoreError> {
    let failed = |error| StoreError::failed(path, error);
    create_database(path).await.map_err(failed)?;
    // A symbolic link to the database has to find the same lock as the database itself.
    let real = tokio::fs::canonicalize(path).await.map_err(failed)?;
    let mut name = real.into_os_string();
    name.push(".lock");
    let file = private_file()
        .create(true)
        .truncate(false)
        .open(name)
        .await
        .map_err(failed)?
        .into_std()
        .await;
    let lock = take(file, path).await?;
    // SQLite would open a read-only file and leave files next to it that stay in the way, so this is
    // checked now, before SQLite holds a lock that closing the file would release.
    private_file().open(path).await.map_err(failed)?;
    Ok(lock)
}

/// Locks the file, and waits a moment if something has it.
async fn take(file: File, path: &Path) -> Result<Lock, StoreError> {
    let given_up = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < given_up => {
                sleep(Duration::from_millis(10)).await;
            }
            Err(TryLockError::WouldBlock) => {
                let path = path.to_owned();
                return Err(StoreError::InUse { path });
            }
            Err(TryLockError::Error(error)) => return Err(StoreError::failed(path, error)),
        }
    }
}

/// Only this account may read the files, because the database holds what was said, which can
/// include secrets.
fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).mode(0o600);
    options
}

/// Creates an empty database, so that SQLite does not create one that other accounts can read.
/// SQLite gives the files next to it the same mode.
async fn create_database(path: &Path) -> io::Result<()> {
    // A file that is there is not opened: closing it again would release the locks of SQLite on it.
    match private_file().create_new(true).open(path).await {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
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
    // This reads the whole database, so opening takes longer the bigger it gets.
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
    // A released file in `migrations` must never change, comments included, because sqlx checks each
    // file by its checksum and refuses the database when it differs.
    sqlx::migrate!()
        .run(pool)
        .await
        .map_err(|error| StoreError::from_migration(path, error))?;
    // Only now, because changing the journal mode writes to the file.
    write_ahead_log(pool, path).await
}

/// SQLite keeps the old journal mode without an error when it cannot change it.
async fn write_ahead_log(pool: &SqlitePool, path: &Path) -> Result<(), StoreError> {
    // All rows, because the change is committed after the last one, and `fetch_one` would drop the
    // error of that commit.
    let modes: Vec<String> = sqlx::query_scalar("PRAGMA journal_mode = WAL")
        .fetch_all(pool)
        .await
        .map_err(|error| StoreError::from_sqlite(path, error))?;
    if modes == ["wal"] {
        Ok(())
    } else {
        let mode = modes.concat();
        let reason = format!("it cannot use a write-ahead log, only the journal mode {mode}");
        Err(StoreError::failed(path, reason))
    }
}

async fn connect(path: &Path) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .busy_timeout(BUSY_WAIT)
        .synchronous(SqliteSynchronous::Full)
        // Without this, macOS keeps the last commits in the drive's cache, where a power cut loses
        // them.
        .pragma("fullfsync", "ON")
        // Overwrites what is deleted.
        .pragma("secure_delete", "ON");
    // One connection, so that commits wait for each other and no session can lock out another.
    SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        // A read that is given up while sqlx pings the idle connection would close it.
        .test_before_acquire(false)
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
    async fn opening_waits_for_a_host_that_is_still_closing()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sessions.db");
        let closing = database(&path).await?;
        // SQLite holds this lock while it empties the log of a database that it closes.
        for statement in [
            "PRAGMA locking_mode = EXCLUSIVE",
            "BEGIN IMMEDIATE",
            "COMMIT",
        ] {
            sqlx::raw_sql(statement).execute(&closing).await?;
        }
        let slow_disk = tokio::spawn(async move {
            sleep(Duration::from_secs(6)).await;
            closing.close().await;
        });

        database(&path).await?;

        slow_disk.await?;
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
    async fn a_lock_that_a_killed_host_left_in_a_starting_program_is_waited_for()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let host = File::create(folder.path().join("sessions.db.lock"))?;
        host.try_lock()?;
        // The host is killed without unlocking, and the program lets go when it runs.
        let starting = host.try_clone()?;
        drop(host);
        let runs = tokio::spawn(async move {
            sleep(Duration::from_millis(100)).await;
            drop(starting);
        });

        lock(&folder.path().join("sessions.db")).await?;

        runs.await?;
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
