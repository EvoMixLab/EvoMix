use std::fmt;

use super::Host;
use crate::{AgentKind, Codex, Environment, Program, codex};

/// A model that an agent offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// What the agent is started with.
    pub id: String,
    /// For people to read.
    pub name: String,
}

/// Why an agent has not told its models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelsError {
    pub reason: String,
}

/// Claude Code has no list to ask for; its documentation names one short name per family.
const CLAUDE_CODE_MODELS: [(&str, &str); 4] = [
    ("fable", "Fable"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];

impl Host {
    /// The models that this agent offers. They are kept until [`Host::agents`] is called again.
    pub async fn models(&self, agent: AgentKind) -> Result<Vec<Model>, ModelsError> {
        match agent {
            AgentKind::Codex => {
                let found = self.found().await.map_err(ModelsError::new)?;
                let ask = || self.ask_codex(&found.environment);
                found.codex_models.get_or_try_init(ask).await.cloned()
            }
            AgentKind::ClaudeCode => Ok(CLAUDE_CODE_MODELS
                .iter()
                .map(|(id, name)| Model {
                    id: (*id).to_owned(),
                    name: (*name).to_owned(),
                })
                .collect()),
        }
    }

    async fn ask_codex(&self, environment: &Environment) -> Result<Vec<Model>, ModelsError> {
        let program = Program::find::<Codex>(environment.clone()).await;
        let program = program.map_err(ModelsError::new)?;
        // In the folder of the database, nothing of a project can run.
        let database = tokio::fs::canonicalize(self.store.path()).await;
        let database = database.map_err(ModelsError::new)?;
        let folder = database.parent();
        let folder = folder.ok_or_else(|| ModelsError::new("its database is in no folder"))?;
        let models = codex::models(&program, folder).await;
        models.map_err(ModelsError::new)
    }
}

impl ModelsError {
    fn new(reason: impl fmt::Display) -> Self {
        let reason = reason.to_string();
        Self { reason }
    }
}

impl fmt::Display for ModelsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the agent has not told its models: {}",
            self.reason
        )
    }
}

impl std::error::Error for ModelsError {}
