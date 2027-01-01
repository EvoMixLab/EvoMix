use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::OnceCell;

use super::{Host, Model};
use crate::{
    Agent, AgentKind, Codex, Environment, EnvironmentError, Program, ProgramError, Version,
};

/// Whether a person can use an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReport {
    pub agent: AgentKind,
    /// The lowest version that EvoMix can work with.
    pub needed: Version,
    pub status: AgentStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentStatus {
    Ready {
        version: Version,
        path: PathBuf,
    },
    /// No folder in `PATH` has its program.
    Missing,
    TooOld {
        version: Version,
        path: PathBuf,
    },
    /// The program does not start, or does not tell its version.
    NoVersion {
        path: PathBuf,
        reason: String,
    },
}

/// What the host has found out since it last read the shell.
pub(super) struct Found {
    pub environment: Environment,
    pub codex_models: OnceCell<Vec<Model>>,
}

impl Host {
    /// Reads the variables of the shell again, and looks for every agent. The variables are kept for
    /// the agents that start after that.
    pub async fn agents(&self) -> Result<Vec<AgentReport>, EnvironmentError> {
        let found = self.read_shell(&mut *self.found.lock().await).await?;
        let codex = report::<Codex>(&found.environment).await;
        let claude_code = report::<crate::ClaudeCode>(&found.environment).await;
        Ok(vec![codex, claude_code])
    }

    /// What is known already. Reads the shell if that has not worked yet.
    pub(super) async fn found(&self) -> Result<Arc<Found>, EnvironmentError> {
        let mut found = self.found.lock().await;
        if let Some(found) = &*found {
            return Ok(found.clone());
        }
        self.read_shell(&mut found).await
    }

    /// Makes the next one who asks read the shell again.
    pub(super) async fn forget(&self) {
        *self.found.lock().await = None;
    }

    async fn read_shell(
        &self,
        found: &mut Option<Arc<Found>>,
    ) -> Result<Arc<Found>, EnvironmentError> {
        // Nothing old may take the place of what cannot be read any more.
        *found = None;
        let environment = Environment::of_shell(&self.shell).await?;
        let new = Found {
            environment,
            codex_models: OnceCell::new(),
        };
        Ok(found.insert(Arc::new(new)).clone())
    }
}

async fn report<A: Agent>(environment: &Environment) -> AgentReport {
    let status = match Program::find::<A>(environment.clone()).await {
        Ok(Program { version, path, .. }) => AgentStatus::Ready { version, path },
        Err(ProgramError::Missing { .. }) => AgentStatus::Missing,
        Err(ProgramError::TooOld { path, found, .. }) => AgentStatus::TooOld {
            version: found,
            path,
        },
        Err(ProgramError::NoVersion { path, reason }) => AgentStatus::NoVersion {
            path,
            reason: reason.to_string(),
        },
    };
    AgentReport {
        agent: A::KIND,
        needed: A::LOWEST_VERSION,
        status,
    }
}
