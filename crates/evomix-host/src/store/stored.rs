use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use sqlx::{query, query_as, query_scalar};

use super::list::{stored_agent, stored_state};
use super::state::{Standing, has_allowed_edits};
use super::{Store, StoreError, integer};
use crate::{AgentKind, SessionEvent, SessionId};

/// What the database has about a session, so that it can go on.
pub(crate) struct Stored {
    pub id: SessionId,
    pub agent: AgentKind,
    pub folder: PathBuf,
    pub model: Option<String>,
    pub standing: Standing,
    /// The one of its last event.
    pub number: u64,
}

type Row = (
    String,
    Vec<u8>,
    Option<String>,
    String,
    String,
    Option<String>,
    u64,
    u64,
    u64,
);

impl Store {
    pub(crate) async fn session(&self, id: &SessionId) -> Result<Stored, StoreError> {
        let pool = self.pool.clone();
        let query = "SELECT agent, folder, model, title, state, resume, taken, last_message, \
                     (SELECT COALESCE(MAX(number), 0) FROM event WHERE session = session.id) \
                     FROM session WHERE id = ?";
        let query = query_as(query).bind(id.0.clone());
        let row = self.read(async move { query.fetch_optional(&pool).await });
        let Some(row) = row.await? else {
            return Err(self.unknown(id));
        };
        stored(id, row).map_err(|error| self.broken(error))
    }

    pub(super) fn unknown(&self, session: &SessionId) -> StoreError {
        StoreError::failed(&self.path, format!("it has no session {}", session.0))
    }

    /// The messages with a higher number than this, and which of them a hook has blocked. A long
    /// answer can follow a message, so the other events are left out here.
    pub(super) async fn messages_after(
        &self,
        session: &SessionId,
        number: u64,
    ) -> Result<Vec<SessionEvent>, StoreError> {
        let query = r#"SELECT number, body FROM event WHERE session = ? AND number > ?
            AND (message_id IS NOT NULL OR body LIKE '{"type":"blocked",%') ORDER BY number"#;
        let query = query_as(query)
            .bind(session.0.clone())
            .bind(integer(number));
        self.events(session, query).await
    }

    /// Whether a person has ever allowed all changes to files in this session.
    pub(crate) async fn has_allowed_edits(&self, session: &SessionId) -> Result<bool, StoreError> {
        let query = r#"SELECT number, body FROM event WHERE session = ?
            AND (body LIKE '{"type":"asked",%' OR body LIKE '{"type":"answered",%')
            ORDER BY number"#;
        let query = query_as(query).bind(session.0.clone());
        Ok(has_allowed_edits(self.events(session, query).await?))
    }

    /// Whether a person has said yes to this folder. The path has no symbolic links.
    pub(crate) async fn is_trusted(&self, folder: &Path) -> Result<bool, StoreError> {
        let pool = self.pool.clone();
        let query = "SELECT EXISTS (SELECT 1 FROM trusted_folder WHERE path = ?)";
        let query = query_scalar(query).bind(folder.as_os_str().as_bytes().to_vec());
        self.read(async move { query.fetch_one(&pool).await }).await
    }

    pub(crate) async fn trust(&self, folder: &Path) -> Result<(), StoreError> {
        let pool = self.pool.clone();
        let query = query("INSERT OR IGNORE INTO trusted_folder (path) VALUES (?)");
        let query = query.bind(folder.as_os_str().as_bytes().to_vec());
        let stored = self.on_own_task(async move { query.execute(&pool).await });
        let stored = stored.await?.map_err(|error| self.broken(error));
        stored.map(drop)
    }
}

fn stored(id: &SessionId, row: Row) -> sqlx::Result<Stored> {
    let (agent, folder, model, title, state, resume, taken, last_message, number) = row;
    let mut standing = Standing::new(stored_state(&id.0, &state)?);
    standing.title = title;
    standing.resume = resume;
    standing.taken = taken;
    standing.last_message = last_message;
    Ok(Stored {
        id: id.clone(),
        agent: stored_agent(&id.0, &agent)?,
        folder: OsString::from_vec(folder).into(),
        model,
        standing,
        number,
    })
}
