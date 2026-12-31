//! The types of `evomix-protocol` once more, for TypeScript.

use evomix_host::{AgentKind as Agent, SessionState as State, SessionSummary as Summary};
use nsh_core::prelude::*;

/// One line of the list of sessions.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SessionSummary {
    /// Names the session.
    pub id: String,
    /// The first line of the first message that is not empty, at most 80 characters.
    pub title: String,
    /// What the session is doing.
    pub state: SessionState,
    /// Whether the agent's program is running. Between two turns it is, too.
    pub running: bool,
    /// Who works in the session.
    pub agent: AgentKind,
    /// Without one, the agent's own configuration decides.
    #[prop(nullable)]
    pub model: Option<String>,
    /// Where the agent works.
    pub folder: String,
    /// When the latest message of the person was stored, in milliseconds since 1970.
    pub last_message: f64,
}

/// What a session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum SessionState {
    /// The agent is at work.
    Working,
    /// The agent waits for an answer of the person.
    NeedsAnswer,
    /// The agent has done what it was asked.
    Finished,
    /// The person has stopped the agent.
    Stopped,
    /// Something went wrong.
    Failed,
}

/// A coding agent that EvoMix can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum AgentKind {
    /// Codex.
    Codex,
    /// Claude Code.
    ClaudeCode,
}

impl From<Summary> for SessionSummary {
    fn from(summary: Summary) -> Self {
        Self {
            id: summary.id.0,
            title: summary.title,
            state: summary.state.into(),
            running: summary.running,
            agent: summary.agent.into(),
            model: summary.model,
            folder: summary.folder,
            last_message: summary.last_message as f64,
        }
    }
}

impl From<State> for SessionState {
    fn from(state: State) -> Self {
        match state {
            State::Working => Self::Working,
            State::NeedsAnswer => Self::NeedsAnswer,
            State::Finished => Self::Finished,
            State::Stopped => Self::Stopped,
            State::Failed => Self::Failed,
        }
    }
}

impl From<Agent> for AgentKind {
    fn from(agent: Agent) -> Self {
        match agent {
            Agent::Codex => Self::Codex,
            Agent::ClaudeCode => Self::ClaudeCode,
        }
    }
}
