use evomix_protocol::Attachment;
use sqlx::query::Query;
use sqlx::sqlite::{Sqlite, SqliteArguments};
use sqlx::{query, query_as, query_scalar};

use super::{Store, StoreError};

impl Store {
    /// Stores an attachment for a message that is not sent yet.
    pub(crate) async fn add_attachment(&self, attachment: &Attachment) -> Result<(), StoreError> {
        let body = serde_json::to_string(attachment)
            .map_err(|error| StoreError::failed(&self.path, error))?;
        let query = query("INSERT INTO attachment (id, body) VALUES (?, ?)");
        let query = query.bind(attachment.id.clone()).bind(body);
        self.change(query).await.map(drop)
    }

    /// The identifiers of all attachments, each with whether it was sent.
    pub(crate) async fn attachments(&self) -> Result<Vec<(String, bool)>, StoreError> {
        let pool = self.pool.clone();
        let query = query_as("SELECT id, sent FROM attachment");
        self.read(async move { query.fetch_all(&pool).await }).await
    }

    /// The sent ones whose session has been deleted.
    pub(crate) async fn abandoned_attachments(&self) -> Result<Vec<String>, StoreError> {
        let pool = self.pool.clone();
        let query = query_scalar("SELECT id FROM attachment WHERE sent AND session IS NULL");
        self.read(async move { query.fetch_all(&pool).await }).await
    }

    /// Forgets one that was never sent, and says whether there was one.
    pub(crate) async fn forget_unsent(&self, id: &str) -> Result<bool, StoreError> {
        let query = query("DELETE FROM attachment WHERE id = ? AND NOT sent");
        Ok(self.change(query.bind(id.to_owned())).await? > 0)
    }

    /// Forgets one whose session has been deleted.
    pub(crate) async fn forget_abandoned(&self, id: &str) -> Result<(), StoreError> {
        let query = query("DELETE FROM attachment WHERE id = ? AND sent AND session IS NULL");
        self.change(query.bind(id.to_owned())).await.map(drop)
    }

    /// Returns the number of changed rows.
    async fn change(
        &self,
        query: Query<'static, Sqlite, SqliteArguments>,
    ) -> Result<u64, StoreError> {
        let pool = self.pool.clone();
        let changed = self.on_own_task(async move { query.execute(&pool).await });
        match changed.await? {
            Ok(changed) => Ok(changed.rows_affected()),
            Err(error) => Err(self.broken(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use evomix_protocol::AttachmentKind;
    use tempfile::TempDir;

    use super::*;

    type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A database with these attachments, of which none was sent.
    async fn with(ids: &[&str]) -> Tried<(TempDir, Store)> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        for id in ids {
            let file = Attachment {
                id: (*id).to_owned(),
                kind: AttachmentKind::File,
                name: "a.txt".to_owned(),
                path: Some("/a.txt".to_owned()),
                size: Some(1),
                modified: None,
                copy: None,
            };
            store.add_attachment(&file).await?;
        }
        Ok((folder, store))
    }

    async fn change(store: &Store, statements: &'static str) -> sqlx::Result<()> {
        sqlx::raw_sql(statements).execute(&store.pool).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_sent_attachment_is_not_forgotten() -> Tried {
        let (_folder, store) = with(&["sent", "unsent"]).await?;
        change(&store, "UPDATE attachment SET sent = 1 WHERE id = 'sent'").await?;

        assert!(!store.forget_unsent("sent").await?);
        assert!(store.forget_unsent("unsent").await?);

        assert!(!store.forget_unsent("unsent").await?, "it is gone already");
        assert_eq!(store.attachments().await?, [("sent".to_owned(), true)]);
        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_session_leaves_its_attachments_without_one() -> Tried {
        let (_folder, store) = with(&["deleted", "kept", "unsent"]).await?;
        let sessions = "INSERT INTO session (id, agent, folder, running) \
                        VALUES ('gone', 'codex', x'2f', 0), ('there', 'codex', x'2f', 0); \
                        UPDATE attachment SET sent = 1, session = 'gone' WHERE id = 'deleted'; \
                        UPDATE attachment SET sent = 1, session = 'there' WHERE id = 'kept';";
        change(&store, sessions).await?;
        assert!(store.abandoned_attachments().await?.is_empty());

        change(&store, "DELETE FROM session WHERE id = 'gone'").await?;

        assert_eq!(store.abandoned_attachments().await?, ["deleted"]);
        for id in ["deleted", "kept", "unsent"] {
            store.forget_abandoned(id).await?;
        }
        let left = [("kept".to_owned(), true), ("unsent".to_owned(), false)];
        assert_eq!(store.attachments().await?, left);
        Ok(())
    }
}
