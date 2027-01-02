use std::fmt;

use evomix_protocol::{AgentKind, SessionNews, SessionState, SessionSummary};
use sqlx::SqlitePool;
use tokio::sync::watch;

use super::state::Standing;
use crate::{NewSession, SessionId};

/// Every session as the app shows it, so that nobody waits for the disk. Clones share it.
#[derive(Clone)]
pub(super) struct List(watch::Sender<Sessions>);

struct Sessions {
    /// In the order in which they began.
    listed: Vec<Listed>,
    /// The deleted ones, each with the revision of its deletion.
    gone: Vec<(SessionId, u64)>,
    /// The one of the last change.
    revision: u64,
}

struct Listed {
    summary: SessionSummary,
    /// The title that the person has given the session.
    given_title: Option<String>,
    /// Why something that its agents have started may still be running, until a person knows.
    left: Option<String>,
}

type Row = (
    String,
    String,
    Vec<u8>,
    String,
    Option<String>,
    String,
    Option<String>,
    u64,
);

impl List {
    /// Reads the sessions of a host that is starting.
    pub async fn read(pool: &SqlitePool) -> sqlx::Result<Self> {
        let query = "SELECT id, agent, folder, title, given_title, state, model, last_message \
                     FROM session ORDER BY rowid";
        let rows: Vec<Row> = sqlx::query_as(query).fetch_all(pool).await?;
        let listed: sqlx::Result<_> = rows.into_iter().map(listed).collect();
        let sessions = Sessions {
            listed: listed?,
            gone: Vec::new(),
            revision: 1,
        };
        Ok(Self(watch::Sender::new(sessions)))
    }

    /// Waits for changes with a higher revision than this.
    pub async fn after(&self, revision: u64) -> SessionNews {
        let mut sessions = self.0.subscribe();
        // It cannot fail, because this list can still send.
        let _ = sessions
            .wait_for(|sessions| sessions.revision > revision)
            .await;
        let has_changed = |summary: &&SessionSummary| summary.revision > revision;
        let sessions = sessions.borrow();
        let summaries = sessions.listed.iter().map(|listed| &listed.summary);
        // Whoever asks for everything has never heard of them.
        let gone = sessions.gone.iter().filter(|_| revision > 0);
        let gone = gone.filter(|(_, deleted)| *deleted > revision);
        SessionNews {
            sessions: summaries.filter(has_changed).cloned().collect(),
            gone: gone.map(|(session, _)| session.clone()).collect(),
            revision: sessions.revision,
        }
    }

    pub fn has(&self, session: &SessionId) -> bool {
        let sessions = self.0.borrow();
        let mut all = sessions.listed.iter();
        all.any(|listed| listed.summary.id == *session)
    }

    /// Whether this session was deleted since the database was opened.
    pub fn is_gone(&self, session: &SessionId) -> bool {
        let sessions = self.0.borrow();
        sessions.gone.iter().any(|(gone, _)| gone == session)
    }

    /// Adds a session that has just begun.
    pub fn add(&self, new: &NewSession, standing: &Standing) {
        self.0.send_modify(|sessions| {
            sessions.revision += 1;
            let summary = SessionSummary {
                id: new.id.clone(),
                title: standing.title.clone(),
                automatic_title: standing.title.clone(),
                state: standing.state(),
                running: true,
                agent: new.agent,
                model: new.model.clone(),
                folder: new.folder.to_string_lossy().into_owned(),
                last_message: standing.last_message,
                requests: standing.requests(),
                waits_since: standing.waits_since(),
                revision: sessions.revision,
            };
            sessions.listed.push(Listed {
                summary,
                given_title: None,
                left: None,
            });
        });
    }

    /// Takes a session out that has just been deleted.
    pub fn remove(&self, session: &SessionId) {
        self.0.send_modify(|sessions| {
            sessions
                .listed
                .retain(|listed| listed.summary.id != *session);
            sessions.revision += 1;
            sessions.gone.push((session.clone(), sessions.revision));
        });
    }

    /// Changes a session, except for the title that people see. Nobody learns of it if the session is
    /// the same afterwards.
    pub fn change(&self, session: &SessionId, change: impl FnOnce(&mut SessionSummary)) {
        self.change_listed(session, |listed| change(&mut listed.summary));
    }

    /// Gives a session this title, or takes the given one back.
    pub fn rename(&self, session: &SessionId, title: Option<String>) {
        self.change_listed(session, |listed| listed.given_title = title);
    }

    /// Something that an agent of this session has started may still be running, for this reason.
    pub fn leave(&self, session: &SessionId, reason: String) {
        self.change_listed(session, |listed| listed.left = Some(reason));
    }

    /// Takes that reason, so that nobody has to hear it twice.
    pub fn take_left(&self, session: &SessionId) -> Option<String> {
        let mut left = None;
        self.change_listed(session, |listed| left = listed.left.take());
        left
    }

    fn change_listed(&self, session: &SessionId, change: impl FnOnce(&mut Listed)) {
        self.0.send_if_modified(|sessions| {
            let mut all = sessions.listed.iter_mut();
            // From the end, because most changes are in new sessions.
            let Some(listed) = all.rfind(|listed| listed.summary.id == *session) else {
                return false;
            };
            let before = listed.summary.clone();
            change(listed);
            let Listed {
                summary,
                given_title,
                ..
            } = listed;
            let title = given_title.as_ref().unwrap_or(&summary.automatic_title);
            summary.title = title.clone();
            if *summary == before {
                return false;
            }
            sessions.revision += 1;
            summary.revision = sessions.revision;
            true
        });
    }
}

/// A line of the list from its row in the database.
fn listed(row: Row) -> sqlx::Result<Listed> {
    let (id, agent, folder, automatic_title, given_title, state, model, last_message) = row;
    let summary = SessionSummary {
        title: given_title.as_ref().unwrap_or(&automatic_title).clone(),
        automatic_title,
        state: stored_state(&id, &state)?,
        running: false,
        agent: stored_agent(&id, &agent)?,
        model,
        folder: String::from_utf8_lossy(&folder).into_owned(),
        last_message,
        requests: Vec::new(),
        waits_since: None,
        revision: 1,
        id: SessionId(id),
    };
    Ok(Listed {
        summary,
        given_title,
        left: None,
    })
}

pub(super) fn stored_agent(session: &str, agent: &str) -> sqlx::Result<AgentKind> {
    AgentKind::from_stored(agent).ok_or_else(|| unknown(session, "agent", agent))
}

pub(super) fn stored_state(session: &str, state: &str) -> sqlx::Result<SessionState> {
    SessionState::from_stored(state).ok_or_else(|| unknown(session, "state", state))
}

fn unknown(session: &str, what: &str, stored: &str) -> sqlx::Error {
    let reason = format!("session {session} has the unknown {what} {stored}");
    sqlx::Error::Decode(reason.into())
}

/// Leaves out the titles, because they are what people have written.
impl fmt::Debug for List {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sessions = self.0.borrow().listed.len();
        let mut list = formatter.debug_struct("List");
        list.field("sessions", &sessions).finish_non_exhaustive()
    }
}
