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
    listed: Vec<Listed>,
    /// The highest one of a session.
    revision: u64,
}

struct Listed {
    summary: SessionSummary,
    /// The title that the person has given the session.
    given_title: Option<String>,
}

type Row = (
    String,
    String,
    Vec<u8>,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    u64,
);

impl List {
    /// Reads the sessions of a host that is starting.
    pub async fn read(pool: &SqlitePool) -> sqlx::Result<Self> {
        let query = "SELECT id, agent, folder, title, given_title, state, mode, model, effort, \
                     last_message FROM session ORDER BY rowid";
        let rows: Vec<Row> = sqlx::query_as(query).fetch_all(pool).await?;
        let listed: sqlx::Result<_> = rows.into_iter().map(listed).collect();
        let sessions = Sessions {
            listed: listed?,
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
        let summaries = sessions.listed.iter().map(|listed| &listed.summary);
        summaries.filter(has_changed).cloned().collect()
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
                choices: new.choices.clone(),
                uses: Uses::default(),
                choice_waits: false,
                folder: new.folder.to_string_lossy().into_owned(),
                last_message: standing.last_message,
                requests: standing.requests(),
                waits_since: standing.waits_since(),
                revision: sessions.revision,
            };
            sessions.listed.push(Listed {
                summary,
                given_title: None,
            });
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
    let (id, agent, folder, automatic_title, given_title, state, mode, model, effort, last_message) =
        row;
    let summary = SessionSummary {
        title: given_title.as_ref().unwrap_or(&automatic_title).clone(),
        automatic_title,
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
    };
    Ok(Listed {
        summary,
        given_title,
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
        let sessions = self.0.borrow().listed.len();
        let mut list = formatter.debug_struct("List");
        list.field("sessions", &sessions).finish_non_exhaustive()
    }
}
