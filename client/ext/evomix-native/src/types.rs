//! The types of `evomix-protocol` once more, for TypeScript.

use evomix_host::{
    self as host, AgentKind as Agent, SessionState as State, SessionSummary as Summary,
};
use evomix_host::{MessageId, SessionId};
use nsh_core::prelude::*;

use crate::problem::Problem;

/// One line of the list of sessions.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SessionSummary {
    /// Names the session.
    pub id: String,
    /// What people see: the title that they have given the session, or else the automatic one.
    pub title: String,
    /// The first line of the first message that has text or attachments, at most 80 characters. Without text, the
    /// name of the first attachment.
    pub automatic_title: String,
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
    /// The numbers of its open requests, the oldest first.
    pub requests: Vec<f64>,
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
            automatic_title: summary.automatic_title,
            state: summary.state.into(),
            running: summary.running,
            agent: summary.agent.into(),
            model: summary.model,
            folder: summary.folder,
            last_message: summary.last_message as f64,
            requests: summary
                .requests
                .into_iter()
                .map(|number| number as f64)
                .collect(),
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

/// A session that is about to begin, with its first message.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct NewSession {
    /// Names the session.
    pub id: String,
    /// Who works in the session.
    pub agent: AgentKind,
    /// Where the agent works.
    pub folder: String,
    /// Without one, the agent's own configuration decides.
    #[prop(nullable)]
    pub model: Option<String>,
    /// Names the message.
    pub message: String,
    /// What the agent should do.
    pub text: String,
}

/// Whether a person can use an agent.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct AgentReport {
    /// Which agent it is.
    pub agent: AgentKind,
    /// Whether it can be used, or why not.
    pub status: AgentStatus,
    /// The version that was found.
    #[prop(nullable)]
    pub found: Option<String>,
    /// The lowest version that EvoMix can work with.
    pub needed: String,
    /// Its program.
    #[prop(nullable)]
    pub path: Option<String>,
    /// Why it does not tell its version.
    #[prop(nullable)]
    pub reason: Option<String>,
}

/// What EvoMix knows about the program of an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum AgentStatus {
    /// It can be used.
    Ready,
    /// No folder in `PATH` has it.
    Missing,
    /// EvoMix needs a newer version.
    TooOld,
    /// It does not start, or does not tell its version.
    NoVersion,
}

/// The agents, or why EvoMix cannot look for them.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct AgentsAnswer {
    /// Every agent that EvoMix can run.
    pub agents: Vec<AgentReport>,
    /// Why there are none.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

/// A model that an agent offers.
#[derive(Debug, Clone, PartialEq, Eq, JsObject)]
pub struct Model {
    /// What the agent is started with.
    pub id: String,
    /// For people to read.
    pub name: String,
}

/// The models of an agent, or why it has not told them.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ModelsAnswer {
    /// In the order of the agent.
    pub models: Vec<Model>,
    /// Why there are none.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

impl From<NewSession> for host::NewSession {
    fn from(new: NewSession) -> Self {
        Self {
            id: SessionId(new.id),
            agent: new.agent.into(),
            folder: new.folder.into(),
            model: new.model,
            message: MessageId(new.message),
            text: new.text,
            attachments: Vec::new(),
        }
    }
}

impl From<AgentKind> for Agent {
    fn from(agent: AgentKind) -> Self {
        match agent {
            AgentKind::Codex => Self::Codex,
            AgentKind::ClaudeCode => Self::ClaudeCode,
        }
    }
}

impl From<host::AgentReport> for AgentReport {
    fn from(report: host::AgentReport) -> Self {
        let (status, found, path, reason) = match report.status {
            host::AgentStatus::Ready { version, path } => {
                (AgentStatus::Ready, Some(version), Some(path), None)
            }
            host::AgentStatus::Missing => (AgentStatus::Missing, None, None, None),
            host::AgentStatus::TooOld { version, path } => {
                (AgentStatus::TooOld, Some(version), Some(path), None)
            }
            host::AgentStatus::NoVersion { path, reason } => {
                (AgentStatus::NoVersion, None, Some(path), Some(reason))
            }
        };
        Self {
            agent: report.agent.into(),
            status,
            found: found.map(|version| version.to_string()),
            needed: report.needed.to_string(),
            path: path.map(|path| path.display().to_string()),
            reason,
        }
    }
}

impl From<Result<Vec<host::AgentReport>, Problem>> for AgentsAnswer {
    fn from(found: Result<Vec<host::AgentReport>, Problem>) -> Self {
        let (agents, problem) = split(found);
        let agents = agents.into_iter().map(AgentReport::from).collect();
        Self { agents, problem }
    }
}

impl From<Result<Vec<host::Model>, Problem>> for ModelsAnswer {
    fn from(told: Result<Vec<host::Model>, Problem>) -> Self {
        let (models, problem) = split(told);
        let models = models.into_iter();
        let models = models.map(|host::Model { id, name }| Model { id, name });
        Self {
            models: models.collect(),
            problem,
        }
    }
}

fn split<T: Default>(answer: Result<T, Problem>) -> (T, Option<Problem>) {
    match answer {
        Ok(found) => (found, None),
        Err(problem) => (T::default(), Some(problem)),
    }
}
