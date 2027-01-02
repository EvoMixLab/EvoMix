//! From a stored session to an agent that runs. What fails on this way becomes a part of the
//! conversation, so the reasons are for people to read.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustix::io::Errno;

use super::Host;
use crate::acp::{AcpServer, AcpServerConfig};
use crate::conversation::does_not_start;
use crate::message::Message;
use crate::session::Unread;
use crate::store::Journal;
use crate::{
    Agent, AgentKind, ClaudeCode, ClaudeCodeDriver, Codex, CodexSettings, Program, ProgramError,
    Session, Setup, Start,
};

/// A session whose agent has to start.
pub(super) struct Launch {
    pub agent: AgentKind,
    /// Where a person lets agents work, or why the run cannot begin.
    pub folder: Result<PathBuf, String>,
    pub model: Option<String>,
    /// Whether a person has allowed all changes to files in an earlier run.
    pub edits_were_allowed: bool,
    pub journal: Journal,
    /// The messages that the agent does not know, the oldest first.
    pub waiting: Vec<(u64, Message)>,
}

/// The most characters that this agent takes in one text.
pub(super) const fn longest_text(agent: AgentKind) -> usize {
    match agent {
        AgentKind::Codex => Codex::LONGEST_TEXT,
        AgentKind::ClaudeCode => ClaudeCode::LONGEST_TEXT,
    }
}

impl Host {
    /// Returns at once.
    pub(super) fn launch(&self, launch: Launch) -> Session {
        match launch.agent {
            AgentKind::Codex => self.run(Codex::new(CodexSettings::default()), launch),
            AgentKind::ClaudeCode => self.run_claude_code(launch),
        }
    }

    /// Claude Code runs on a terminal, behind the ACP server of this crate in this process.
    fn run_claude_code(&self, launch: Launch) -> Session {
        let setup = Setup {
            folder: launch.folder.clone().unwrap_or_default(),
            resume: launch.journal.resume(),
            model: launch.model,
        };
        let host = self.clone();
        let start = async move {
            let folder = launch.folder?;
            let Program {
                path,
                version,
                environment,
            } = host.find::<ClaudeCode>().await?;
            let trusted = super::trust::repository_root(&folder)
                .await
                .unwrap_or(folder);
            let _trust = crate::claude_trust::trust_in_claude_code(&environment, &trusted)
                .await
                .map_err(|error| error.to_string())?;
            let config = AcpServerConfig {
                home: environment.get("HOME").map(PathBuf::from),
                // A question waits until somebody answers it.
                approval_expiry: Duration::ZERO,
                ..AcpServerConfig::default()
            };
            let driver = ClaudeCodeDriver::with_program(path, version, environment);
            let server = AcpServer::new(Arc::new(driver), config);
            Ok(Start::Server(Box::new(move |incoming, outgoing| {
                Box::pin(async move {
                    server
                        .serve(incoming, outgoing)
                        .await
                        .map_err(|error| error.to_string())
                })
            })))
        };
        let unread = Unread {
            messages: launch.waiting,
            files: self.attachments.files().clone(),
        };
        let mut agent = ClaudeCode::new();
        if launch.edits_were_allowed {
            agent = agent.in_manual_mode();
        }
        Session::run(
            agent,
            &setup,
            start,
            launch.journal,
            unread,
            self.checks.clone(),
        )
    }

    fn run<A: Agent>(&self, agent: A, launch: Launch) -> Session {
        let setup = Setup {
            folder: launch.folder.clone().unwrap_or_default(),
            resume: launch.journal.resume(),
            model: launch.model,
        };
        let arguments = agent.arguments(&setup);
        let host = self.clone();
        let start = async move {
            let folder = launch.folder?;
            let mut command = host.find::<A>().await?.command();
            command.args(arguments).current_dir(folder);
            Ok(Start::Program(command))
        };
        let unread = Unread {
            messages: launch.waiting,
            files: self.attachments.files().clone(),
        };
        Session::run(
            agent,
            &setup,
            start,
            launch.journal,
            unread,
            self.checks.clone(),
        )
    }

    /// Finds the program of an agent with the variables that are known.
    async fn find<A: Agent>(&self) -> Result<Program, String> {
        let found = self.found().await.map_err(|error| {
            let what = "EvoMix cannot read the settings of your shell";
            let name = A::KIND.name();
            format!("{what}, so it cannot find {name}.\n{}", error.reason)
        })?;
        let program = Program::find::<A>(found.environment.clone()).await;
        if program.is_err() {
            // An installation can change the variables, so the next start reads them again.
            self.forget().await;
        }
        program.map_err(explain::<A>)
    }
}

fn explain<A: Agent>(error: ProgramError) -> String {
    let (name, lowest) = (A::KIND.name(), A::LOWEST_VERSION);
    let install = format!("Install {name} {lowest} or later. Then send the message again.");
    match error {
        ProgramError::Missing { .. } => format!("{name} is not installed.\n{install}"),
        ProgramError::TooOld { found, .. } => format!("{name} {found} is too old.\n{install}"),
        ProgramError::NoVersion { path, reason } => does_not_start(A::KIND, &path, &reason),
    }
}

pub(super) fn cannot_open(folder: &Path, reason: &io::Error) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str()).display();
    // macOS answers like this for a folder that a person has to allow.
    let is_private = cfg!(target_os = "macos") && Errno::from_io_error(reason) == Some(Errno::PERM);
    let allow = "\nAllow EvoMix to use it in System Settings > Privacy & Security > \
                 Files and Folders. Then send the message again.";
    let allow = if is_private { allow } else { "" };
    format!("EvoMix cannot open \"{name}\".{allow}\n{reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_macos_refuses_says_where_to_allow_it() {
        let text = cannot_open(Path::new("/code/web-shop"), &Errno::PERM.into());

        let allow = "Allow EvoMix to use it in System Settings > Privacy & Security > \
                     Files and Folders. Then send the message again.";
        let mut lines = vec!["EvoMix cannot open \"web-shop\"."];
        lines.extend(cfg!(target_os = "macos").then_some(allow));
        lines.push("Operation not permitted (os error 1)");
        assert_eq!(text, lines.join("\n"));
    }
}
