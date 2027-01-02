use crate::SessionId;

/// A coding agent that EvoMix can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Codex,
    ClaudeCode,
}

impl AgentKind {
    /// For people to read.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
        }
    }

    /// Its name in the database.
    #[must_use]
    pub const fn stored(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude",
        }
    }

    #[must_use]
    pub fn from_stored(name: &str) -> Option<Self> {
        let all = [Self::Codex, Self::ClaudeCode];
        all.into_iter().find(|agent| agent.stored() == name)
    }
}

/// What a session is doing, for the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Working,
    NeedsAnswer,
    Finished,
    Stopped,
    Failed,
}

impl SessionState {
    /// Its name in the database.
    #[must_use]
    pub const fn stored(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::NeedsAnswer => "needs_answer",
            Self::Finished => "finished",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn from_stored(name: &str) -> Option<Self> {
        let at_work = [Self::Working, Self::NeedsAnswer];
        let over = [Self::Finished, Self::Stopped, Self::Failed];
        let mut all = at_work.into_iter().chain(over);
        all.find(|state| state.stored() == name)
    }
}

/// One line of the list of sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: SessionId,
    /// What people see: the title that they have given the session, or else the automatic one.
    pub title: String,
    /// The first line of the first message that is not empty, at most 80 characters.
    pub automatic_title: String,
    pub state: SessionState,
    /// Whether the agent's program is running. Between two turns it is, too.
    pub running: bool,
    pub agent: AgentKind,
    /// Without one, the agent's own configuration decides.
    pub model: Option<String>,
    /// For people to read. The host keeps the exact bytes.
    pub folder: String,
    /// When the latest message of the person was stored, in milliseconds since 1970.
    pub last_message: u64,
    /// The numbers of the events with the open requests, the oldest first.
    pub requests: Vec<u64>,
    /// When the oldest open request was asked, in milliseconds since 1970.
    pub waits_since: Option<u64>,
    /// Grows with every change of any session, as long as the host runs.
    pub revision: u64,
}

/// What has changed in the list of sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionNews {
    /// New ones and changed ones.
    pub sessions: Vec<SessionSummary>,
    /// Deleted ones. Whoever asks from 0 gets none, and forgets every session that is not in `sessions`.
    pub gone: Vec<SessionId>,
    /// For the next question.
    pub revision: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Databases have these names, so a change here makes their sessions unreadable.
    #[test]
    fn agents_and_states_keep_their_stored_names() {
        for (agent, stored) in [
            (AgentKind::Codex, "codex"),
            (AgentKind::ClaudeCode, "claude"),
        ] {
            assert_eq!(agent.stored(), stored);
            assert_eq!(AgentKind::from_stored(stored), Some(agent));
        }
        for (state, stored) in [
            (SessionState::Working, "working"),
            (SessionState::NeedsAnswer, "needs_answer"),
            (SessionState::Finished, "finished"),
            (SessionState::Stopped, "stopped"),
            (SessionState::Failed, "failed"),
        ] {
            assert_eq!(state.stored(), stored);
            assert_eq!(SessionState::from_stored(stored), Some(state));
        }
        assert_eq!(AgentKind::from_stored("Codex"), None);
        assert_eq!(SessionState::from_stored(""), None);
    }
}
