//! What deleted rows leave in the files. SQLite overwrites them, but while it moves others, pieces can
//! stay in gaps where only a program that reads the raw bytes finds them.

use rustix::fs::statvfs;
use sqlx::query_scalar;
use tokio::fs::metadata;
use tokio::task::spawn_blocking;

use super::{Store, StoreError, TracesError};

/// Says that something was deleted since the file was last written anew.
pub(super) const MARK: &str = "PRAGMA user_version = 1";

/// The log has what the rows were before.
const EMPTY_LOG: &str = "PRAGMA wal_checkpoint(TRUNCATE)";

/// In this order, because only the last one says that nothing is left. Whoever is stopped before it
/// does all of them again.
const WRITE_ANEW: [&str; 3] = ["VACUUM", EMPTY_LOG, "PRAGMA user_version = 0"];

impl Store {
    /// Whether something was deleted since the file was last written anew.
    pub(crate) async fn has_traces(&self) -> Result<bool, StoreError> {
        let pool = self.pool.clone();
        let mark = query_scalar("PRAGMA user_version");
        let mark: i64 = self
            .read(async move { mark.fetch_one(&pool).await })
            .await?;
        Ok(mark != 0)
    }

    /// For whoever is about to delete something that belongs to a deleted session.
    pub(crate) async fn mark(&self) -> Result<(), StoreError> {
        self.run(MARK).await
    }

    /// Empties the log, if something was deleted since the file was last written anew.
    pub(crate) async fn clean_log(&self) -> Result<(), StoreError> {
        if self.has_traces().await? {
            self.empty_log().await?;
        }
        Ok(())
    }

    async fn empty_log(&self) -> Result<(), StoreError> {
        self.run(EMPTY_LOG).await
    }

    /// Removes the last traces of everything that was deleted. Nothing can be saved meanwhile. At
    /// least `spare` bytes stay free on the disk.
    pub(crate) async fn write_anew(&self, spare: u64) -> Result<(), TracesError> {
        // So that the file has everything, and its size counts.
        self.empty_log().await?;
        let failed = |error| StoreError::failed(&self.path, error);
        let size = metadata(&self.path).await.map_err(failed)?.len();
        let path = self.path.clone();
        let disk = self.joined(spawn_blocking(move || statvfs(&*path)).await)?;
        let disk = disk.map_err(|error| StoreError::failed(&self.path, error))?;
        let free = disk.f_bavail.saturating_mul(disk.f_frsize);
        // One copy is a file of its own, and the other goes through the log.
        let needed = size.saturating_mul(2).saturating_add(spare);
        if free < needed {
            return Err(TracesError::NoRoom { needed, free });
        }
        for statement in WRITE_ANEW {
            self.run(statement).await?;
        }
        Ok(())
    }

    /// Runs one of the statements above.
    async fn run(&self, statement: &'static str) -> Result<(), StoreError> {
        let pool = self.pool.clone();
        let results = query_scalar::<_, i64>(statement);
        let results = self.on_own_task(async move { results.fetch_all(&pool).await });
        let results = results.await?.map_err(|error| self.broken(error))?;
        // Only emptying the log has a result: 1 if somebody else has kept it from ending.
        if results.first().is_some_and(|is_busy| *is_busy != 0) {
            let reason = "another program reads it, so its log cannot be emptied";
            return Err(StoreError::failed(&self.path, reason));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
