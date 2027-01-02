use sqlx::{Connection, query};

use super::traces::MARK;
use super::{Store, StoreError};
use crate::SessionId;

/// Whatever refers to a session has to go before it. What was attached only loses its session, because
/// its record has to stay until its copy is gone.
const ROWS: [&str; 2] = [
    "DELETE FROM event WHERE session = ?",
    "DELETE FROM session WHERE id = ?",
];

impl Store {
    /// Fails for a session that was deleted, also by an earlier host.
    pub(crate) fn check_is_there(&self, session: &SessionId) -> Result<(), StoreError> {
        let is_there = self.list.has(session);
        is_there.then_some(()).ok_or(StoreError::Gone)
    }

    /// Why something that the agents of this session have started may still be running. Says it once.
    pub(crate) fn take_left(&self, session: &SessionId) -> Option<String> {
        self.list.take_left(session)
    }

    /// Deletes a session in which nothing runs any more, or nothing at all. Deleting it again does
    /// nothing. Single pieces of its text can stay in gaps of the file until the next start.
    pub async fn delete(&self, session: &SessionId) -> Result<(), StoreError> {
        let (store, id) = (self.clone(), session.clone());
        let deleting = self.on_own_task(async move { store.delete_now(&id).await });
        deleting.await?.map_err(|error| self.broken(error))
    }

    async fn delete_now(&self, session: &SessionId) -> sqlx::Result<()> {
        // Kept until the session is out of the list too, so that whoever reads it after that knows why
        // there is nothing.
        let mut connection = self.pool.acquire().await?;
        let mut transaction = connection.begin().await?;
        let mut deleted = 0;
        for rows in ROWS {
            let rows = query(rows).bind(&session.0);
            deleted = rows.execute(&mut *transaction).await?.rows_affected();
        }
        if deleted == 0 {
            return Ok(());
        }
        query(MARK).execute(&mut *transaction).await?;
        transaction.commit().await?;
        self.list.remove(session);
        drop(connection);
        self.news.add(session, Err(StoreError::Gone));
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
