use evomix_protocol::Attachment;
use sqlx::query::Query;
use sqlx::sqlite::{Sqlite, SqliteArguments, SqliteConnection};
use sqlx::{query, query_as, query_scalar};

use super::{Store, StoreError};
use crate::{AttachError, Event, SendError, SessionId, Unsendable};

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

    /// What these identifiers name, in the same order. Fails with the first one that this session
    /// cannot send, because it has gone or belongs to another one.
    pub(crate) async fn attachments_for(
        &self,
        session: &SessionId,
        ids: &[String],
    ) -> Result<Vec<Attachment>, SendError> {
        let failed = |error| StoreError::failed(&self.path, error);
        let asked = serde_json::to_string(ids).map_err(failed)?;
        let query = query_as(
            "SELECT asked.value, attachment.body FROM json_each(?) AS asked \
             LEFT JOIN attachment ON attachment.id = asked.value \
             AND (NOT attachment.sent OR attachment.session = ?) ORDER BY asked.key",
        );
        let query = query.bind(asked).bind(session.0.clone());
        let pool = self.pool.clone();
        let read = self.read(async move { query.fetch_all(&pool).await });
        let rows: Vec<(String, Option<String>)> = read.await?;
        let attachment = |(id, body): (String, Option<String>)| match body {
            Some(body) => Ok(serde_json::from_str(&body).map_err(failed)?),
            None => Err(missing(id).into()),
        };
        rows.into_iter().map(attachment).collect()
    }

    /// Forgets one that was never sent. None if there was none, otherwise whether it has a copy.
    pub(crate) async fn forget_unsent(&self, id: &str) -> Result<Option<bool>, StoreError> {
        let query = query_scalar::<Sqlite, String>(
            "DELETE FROM attachment WHERE id = ? AND NOT sent RETURNING body",
        )
        .bind(id.to_owned());
        let pool = self.pool.clone();
        let forgotten = self
            .on_own_task(async move { query.fetch_optional(&pool).await })
            .await?;
        let Some(body) = forgotten.map_err(|error| self.broken(error))? else {
            return Ok(None);
        };
        let attachment: Attachment =
            serde_json::from_str(&body).map_err(|error| StoreError::failed(&self.path, error))?;
        Ok(Some(attachment.copy.is_some()))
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

/// Marks what is attached to these messages as sent in this session. Returns the first one that has
/// gone or belongs to another session, and then the transaction has to be given up.
pub(super) async fn claim(
    connection: &mut SqliteConnection,
    session: &SessionId,
    events: &[Event],
) -> sqlx::Result<Option<String>> {
    let attached = events.iter().flat_map(|event| match event {
        Event::Message { attachments, .. } => &attachments[..],
        _ => &[],
    });
    for Attachment { id, .. } in attached {
        let query = "UPDATE attachment SET session = ?1, sent = 1 \
                     WHERE id = ?2 AND (NOT sent OR session = ?1)";
        let query = sqlx::query(query).bind(&session.0).bind(id);
        if query.execute(&mut *connection).await?.rows_affected() == 0 {
            return Ok(Some(id.clone()));
        }
    }
    Ok(None)
}

/// This one has gone, or belongs to another session.
pub(super) fn missing(id: String) -> Unsendable {
    let reason = AttachError::Missing;
    Unsendable::One { id, reason }
}

#[cfg(test)]
mod tests {
    use evomix_protocol::{AgentKind, AttachmentCopy, AttachmentKind, MessageId};
    use tempfile::TempDir;

    use super::*;
    use crate::message::Message;
    use crate::store::Journal;
    use crate::{Choices, NewSession};

    type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A database with these attachments, of which none was sent.
    async fn with(ids: &[&str]) -> Tried<(TempDir, Store)> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        for id in ids {
            store.add_attachment(&file(id)).await?;
        }
        Ok((folder, store))
    }

    fn file(id: &str) -> Attachment {
        Attachment {
            id: id.to_owned(),
            kind: AttachmentKind::File,
            name: format!("{id}.txt"),
            path: Some(format!("/{id}.txt")),
            size: Some(1),
            modified: None,
            copy: None,
        }
    }

    /// A message with these attachments. Its text is also its identifier.
    fn message(text: &str, attachments: &[&str]) -> Message {
        Message {
            id: MessageId(text.to_owned()),
            text: text.to_owned(),
            attachments: attachments.iter().map(|id| file(id)).collect(),
        }
    }

    /// Stores a session whose first message has these attachments.
    async fn begin(store: &Store, id: &str, attachments: &[&str]) -> Result<Journal, SendError> {
        let first = message("first", attachments);
        let new = NewSession {
            id: SessionId(id.to_owned()),
            agent: AgentKind::Codex,
            folder: "/code".into(),
            choices: Choices::default(),
            message: first.id,
            text: first.text,
            attachments: attachments.iter().map(|id| (*id).to_owned()).collect(),
        };
        Journal::create(store, &new, first.attachments).await
    }

    fn assert_is_missing<T>(result: Result<T, SendError>, id: &str, case: &str) {
        let error = result.err();
        let is_missing = matches!(
            &error,
            Some(SendError::Attachments(Unsendable::One {
                id: missing,
                reason: AttachError::Missing,
            })) if missing == id
        );
        assert!(is_missing, "{case}: {error:?}");
    }

    async fn change(store: &Store, statements: &'static str) -> sqlx::Result<()> {
        sqlx::raw_sql(statements).execute(&store.pool).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_sent_attachment_is_not_forgotten() -> Tried {
        let (_folder, store) = with(&["sent", "unsent"]).await?;
        change(&store, "UPDATE attachment SET sent = 1 WHERE id = 'sent'").await?;

        assert_eq!(store.forget_unsent("sent").await?, None);
        assert_eq!(store.forget_unsent("unsent").await?, Some(false));

        assert_eq!(
            store.forget_unsent("unsent").await?,
            None,
            "it is gone already"
        );
        assert_eq!(store.attachments().await?, [("sent".to_owned(), true)]);
        Ok(())
    }

    #[tokio::test]
    async fn a_draft_reports_whether_it_has_a_copy() -> Tried {
        let (_folder, store) = with(&["text"]).await?;
        let mut picture = file("picture");
        picture.copy = Some(AttachmentCopy {
            file: "picture.png".to_owned(),
            converted: false,
        });
        store.add_attachment(&picture).await?;

        assert_eq!(store.forget_unsent("picture").await?, Some(true));
        assert_eq!(store.forget_unsent("text").await?, Some(false));
        Ok(())
    }

    #[tokio::test]
    async fn a_message_takes_its_attachments_along() -> Tried {
        let (_folder, store) = with(&["1", "2", "3", "unsent"]).await?;

        let mut journal = begin(&store, "s", &["1"]).await?;
        journal.message(message("second", &["2"])).await?;
        // A session can send its own ones again.
        journal.message(message("again", &["1", "2"])).await?;
        let session = journal.session().clone();
        journal.end(Vec::new()).await;
        let stored = store.session(&session).await?;
        Journal::go_on(&store, stored, None, message("third", &["3"])).await?;

        for id in ["1", "2", "3", "unsent"] {
            let expected = (id == "unsent").then_some(false);
            assert_eq!(store.forget_unsent(id).await?, expected, "{id}");
        }
        change(&store, "DELETE FROM event; DELETE FROM session").await?;
        assert_eq!(store.abandoned_attachments().await?.len(), 3);
        Ok(())
    }

    /// Somebody can take it out of a draft in the moment in which that is sent.
    #[tokio::test]
    async fn a_message_without_its_attachment_is_not_stored() -> Tried {
        let other = "INSERT INTO session (id, agent, folder, running) \
                     VALUES ('other', 'codex', x'2f', 0); \
                     UPDATE attachment SET sent = 1, session = 'other' WHERE id = 'lost';";
        for (case, statements) in [
            ("it has gone", "DELETE FROM attachment WHERE id = 'lost'"),
            ("another session has it", other),
            (
                "a deleted session had it",
                "UPDATE attachment SET sent = 1 WHERE id = 'lost'",
            ),
        ] {
            let (_folder, store) = with(&["there", "lost"]).await?;
            change(&store, statements).await?;
            let both = &["there", "lost"];
            let mut journal = begin(&store, "s", &[]).await?;
            let session = journal.session().clone();

            assert_is_missing(begin(&store, "new", both).await, "lost", case);
            // What was not stored yet stays for the next time.
            journal.add(vec![Event::Waiting]);
            assert_is_missing(journal.message(message("a", both)).await, "lost", case);
            assert_eq!(journal.message(message("b", &[])).await?, 3, "{case}");
            journal.end(Vec::new()).await;
            let stored = store.session(&session).await?;
            let result = Journal::go_on(&store, stored, None, message("c", both)).await;
            assert_is_missing(result, "lost", case);

            assert!(store.session(&SessionId("new".to_owned())).await.is_err());
            assert_eq!(store.events_after(&session, 3).await?, [], "{case}");
            assert_eq!(store.forget_unsent("there").await?, Some(false), "{case}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn attachments_come_in_the_order_of_the_message() -> Tried {
        let (_folder, store) = with(&["1", "2", "3", "4"]).await?;
        begin(&store, "s", &["3"]).await?;
        begin(&store, "other", &["4"]).await?;
        let session = SessionId("s".to_owned());
        let found = async |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(|id| (*id).to_owned()).collect();
            store.attachments_for(&session, &ids).await
        };

        for ids in [&[][..], &["2", "3", "1"], &["1", "2", "1"]] {
            let expected: Vec<_> = ids.iter().map(|id| file(id)).collect();
            assert_eq!(found(ids).await?, expected);
        }

        for (ids, missing) in [
            (&["1", "4", "5"][..], "4"),
            (&["5", "4"], "5"),
            (&["\"]"], "\"]"),
        ] {
            assert_is_missing(found(ids).await, missing, missing);
        }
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
