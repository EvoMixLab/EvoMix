use std::fmt;

use evomix_protocol::{AgentKind, Choices, Mode, SessionState, SessionSummary, Uses};
use sqlx::SqlitePool;
use tokio::sync::watch;

use super::state::Standing;
use crate::{NewSession, SessionId};

/// Every session as the app shows it, so that nobody waits for the disk. Clones share it.
#[derive(Clone)]
pub(super) struct List(watch::Sender<Sessions>);

struct Sessions {
    /// In the order in which they began.
    summaries: Vec<SessionSummary>,
    /// The highest one of a session.
    revision: u64,
}

type Row = (
    String,
    String,
    Vec<u8>,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    u64,
);

impl List {
    /// Reads the sessions of a host that is starting.
    pub async fn read(pool: &SqlitePool) -> sqlx::Result<Self> {
        let query = "SELECT id, agent, folder, title, state, mode, model, effort, last_message \
                     FROM session ORDER BY rowid";
        let rows: Vec<Row> = sqlx::query_as(query).fetch_all(pool).await?;
        let summaries: sqlx::Result<_> = rows.into_iter().map(summary).collect();
        let sessions = Sessions {
            summaries: summaries?,
            revision: 1,
        };
        Ok(Self(watch::Sender::new(sessions)))
    }

    /// Waits for sessions with a higher revision than this.
    pub async fn after(&self, revision: u64) -> Vec<SessionSummary> {
        let mut sessions = self.0.subscribe();
        // It cannot fail, because this list can still send.
        let _ = sessions
            .wait_for(|sessions| sessions.revision > revision)
            .await;
        let has_changed = |summary: &&SessionSummary| summary.revision > revision;
        let sessions = sessions.borrow();
        let changed = sessions.summaries.iter().filter(has_changed);
        changed.cloned().collect()
    }

    /// Adds a session that has just begun.
    pub fn add(&self, new: &NewSession, standing: &Standing) {
        self.0.send_modify(|sessions| {
            sessions.revision += 1;
            sessions.summaries.push(SessionSummary {
                id: new.id.clone(),
                title: standing.title.clone(),
                state: standing.state(),
                running: true,
                agent: new.agent,
                choices: new.choices.clone(),
                uses: Uses::default(),
                choice_waits: false,
                folder: new.folder.to_string_lossy().into_owned(),
                last_message: standing.last_message,
                requests: standing.requests(),
                waits_since: standing.waits_since(),
                revision: sessions.revision,
            });
        });
    }

    /// Changes a session. Nobody learns of it if it is the same afterwards.
    pub fn change(&self, session: &SessionId, change: impl FnOnce(&mut SessionSummary)) {
        self.0.send_if_modified(|sessions| {
            let mut summaries = sessions.summaries.iter_mut();
            // From the end, because most changes are in new sessions.
            let Some(summary) = summaries.rfind(|summary| summary.id == *session) else {
                return false;
            };
            let before = summary.clone();
            change(summary);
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
fn summary(row: Row) -> sqlx::Result<SessionSummary> {
    let (id, agent, folder, title, state, mode, model, effort, last_message) = row;
    Ok(SessionSummary {
        title,
        state: stored_state(&id, &state)?,
        running: false,
        agent: stored_agent(&id, &agent)?,
        choices: stored_choices(&id, mode, model, effort)?,
        uses: Uses::default(),
        choice_waits: false,
        folder: String::from_utf8_lossy(&folder).into_owned(),
        last_message,
        requests: Vec::new(),
        waits_since: None,
        revision: 1,
        id: SessionId(id),
    })
}

pub(super) fn stored_agent(session: &str, agent: &str) -> sqlx::Result<AgentKind> {
    AgentKind::from_stored(agent).ok_or_else(|| unknown(session, "agent", agent))
}

pub(super) fn stored_state(session: &str, state: &str) -> sqlx::Result<SessionState> {
    SessionState::from_stored(state).ok_or_else(|| unknown(session, "state", state))
}

/// The mode, the model and the effort, as the columns with these names have them.
pub(super) fn stored_choices(
    session: &str,
    mode: Option<String>,
    model: Option<String>,
    effort: Option<String>,
) -> sqlx::Result<Choices> {
    let mode = mode.map(|mode| {
        let known = Mode::from_stored(&mode);
        known.ok_or_else(|| unknown(session, "mode", &mode))
    });
    Ok(Choices {
        mode: mode.transpose()?,
        model,
        effort,
    })
}

fn unknown(session: &str, what: &str, stored: &str) -> sqlx::Error {
    let reason = format!("session {session} has the unknown {what} {stored}");
    sqlx::Error::Decode(reason.into())
}

/// Leaves out the titles, because they are what people have written.
impl fmt::Debug for List {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sessions = self.0.borrow().summaries.len();
        let mut list = formatter.debug_struct("List");
        list.field("sessions", &sessions).finish_non_exhaustive()
    }
}
