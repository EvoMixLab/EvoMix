use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use evomix_protocol::{Choices, Mode};
use sqlx::{query, query_as, query_scalar};

use super::list::{stored_agent, stored_choices, stored_state};
use super::state::Standing;
use super::{Store, StoreError, integer};
use crate::{AgentKind, SessionEvent, SessionId};

/// What the database has about a session, so that it can go on.
pub(crate) struct Stored {
    pub id: SessionId,
    pub agent: AgentKind,
    pub folder: PathBuf,
    pub choices: Choices,
    pub standing: Standing,
    /// The one of its last event.
    pub number: u64,
}

type Row = (
    String,
    Vec<u8>,
    Option<String>,
    Option<String>,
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
        let query = "SELECT agent, folder, mode, model, effort, title, state, resume, taken, \
                     last_message, \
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

    /// Keeps what a person has chosen for a session.
    pub(crate) async fn choose(
        &self,
        session: &SessionId,
        choices: &Choices,
    ) -> Result<(), StoreError> {
        let pool = self.pool.clone();
        let query = query("UPDATE session SET mode = ?, model = ?, effort = ? WHERE id = ?")
            .bind(choices.mode.map(Mode::stored))
            .bind(choices.model.clone())
            .bind(choices.effort.clone())
            .bind(session.0.clone());
        let stored = self.on_own_task(async move { query.execute(&pool).await });
        let stored = stored.await?.map_err(|error| self.broken(error));
        stored.map(drop)
    }

    /// Shows in the list what was chosen, and whether the agent works with it only from the next message
    /// on.
    pub(crate) fn show_choices(&self, session: &SessionId, choices: Choices, waits: bool) {
        self.list.change(session, |summary| {
            summary.choices = choices;
            summary.choice_waits = waits;
        });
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
    let (agent, folder, mode, model, effort, title, state, resume, taken, last_message, number) =
        row;
    let mut standing = Standing::new(stored_state(&id.0, &state)?);
    standing.title = title;
    standing.resume = resume;
    standing.taken = taken;
    standing.last_message = last_message;
    Ok(Stored {
        id: id.clone(),
        agent: stored_agent(&id.0, &agent)?,
        folder: OsString::from_vec(folder).into(),
        choices: stored_choices(&id.0, mode, model, effort)?,
        standing,
        number,
    })
}
