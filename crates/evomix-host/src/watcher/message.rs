use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus};

use serde::{Deserialize, Serialize};

/// What a watcher starts. The host sends it first.
#[derive(Serialize, Deserialize)]
pub struct Order {
    program: OsString,
    arguments: Vec<OsString>,
    variables: Vec<(OsString, OsString)>,
    folder: Option<OsString>,
}

impl Order {
    /// The agent gets the variables that this command sets, and no others.
    pub fn new(command: &Command) -> Self {
        let variable = |(name, value): (&OsStr, Option<&OsStr>)| Some((name.into(), value?.into()));
        Self {
            program: command.get_program().into(),
            arguments: command.get_args().map(Into::into).collect(),
            variables: command.get_envs().filter_map(variable).collect(),
            folder: command.get_current_dir().map(Into::into),
        }
    }

    pub fn command(self) -> Command {
        let mut command = Command::new(self.program);
        command
            .args(self.arguments)
            .env_clear()
            .envs(self.variables);
        if let Some(folder) = self.folder {
            command.current_dir(folder);
        }
        command
    }
}

/// What a watcher answers.
#[derive(Serialize, Deserialize)]
pub enum Report {
    /// The agent runs, and this is its process number.
    Started(i32),
    Failed(String),
    /// Nothing is left of the agent.
    Ended(End),
}

#[derive(Serialize, Deserialize)]
pub struct End {
    status: i32,
    /// Whether the agent had ended before the host closed the socket.
    pub by_itself: bool,
}

impl End {
    pub fn new(status: i32, by_itself: bool) -> Self {
        Self { status, by_itself }
    }

    pub fn status(&self) -> ExitStatus {
        ExitStatus::from_raw(self.status)
    }
}

/// A message, as it goes over the socket.
pub fn line(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}
