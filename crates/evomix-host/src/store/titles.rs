use sqlx::query;

use super::{Store, StoreError};
use crate::SessionId;

impl Store {
    /// Gives a session this title. Without one, it shows the automatic title again.
    pub(crate) async fn rename(
        &self,
        session: &SessionId,
        title: Option<String>,
    ) -> Result<(), StoreError> {
        let (store, id) = (self.clone(), session.clone());
        let renaming = self.on_own_task(async move { store.rename_now(&id, title).await });
        let is_known = renaming.await?.map_err(|error| self.broken(error))?;
        is_known.then_some(()).ok_or_else(|| self.unknown(session))
    }

    /// Returns whether there is such a session.
    async fn rename_now(&self, session: &SessionId, title: Option<String>) -> sqlx::Result<bool> {
        // Kept until the list has the title too, so that of two titles at once the same one wins in both.
        let mut connection = self.pool.acquire().await?;
        let query = query("UPDATE session SET given_title = ? WHERE id = ?");
        let query = query.bind(title.clone()).bind(session.0.clone());
        let stored = query.execute(&mut *connection).await?;
        self.list.rename(session, title);
        Ok(stored.rows_affected() > 0)
    }
}
