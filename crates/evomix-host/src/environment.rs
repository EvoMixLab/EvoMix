use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::{fmt, io};

use tokio::process::Command;

use crate::output::output_of;

/// The null character separates the variables from what the profile prints.
const REPORT: &str = r"printf '\0'; exec /usr/bin/env -0";

/// What a shell notes for itself. An agent that trusts `PWD` would work in the wrong folder.
const NOTES: [&str; 4] = ["PWD", "OLDPWD", "SHLVL", "_"];

/// The variables that an agent and its tools get.
#[derive(Clone)]
pub struct Environment(Vec<(OsString, OsString)>);

impl Environment {
    /// Reads what the user's profile sets in their login shell, which `SHELL` names. An app that the
    /// system starts does not have these variables, and only the system's own folders in its `PATH`.
    pub async fn of_shell(shell: &Path) -> Result<Self, EnvironmentError> {
        let variables = variables_of(shell).await;
        variables.map(Self).map_err(|reason| EnvironmentError {
            shell: shell.to_owned(),
            reason,
        })
    }

    pub fn get(&self, name: &str) -> Option<&OsStr> {
        let (_, value) = self.0.iter().find(|(key, _)| key == name)?;
        Some(value)
    }

    /// A program that gets these variables and no others.
    pub(crate) fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(self.0.iter().map(|(name, value)| (name, value)));
        command
    }
}

/// Leaves out the values, because some of them are keys.
impl fmt::Debug for Environment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.0.iter().map(|(name, _)| name);
        formatter.debug_list().entries(names).finish()
    }
}

impl<Name: Into<OsString>, Value: Into<OsString>> FromIterator<(Name, Value)> for Environment {
    fn from_iter<Variables: IntoIterator<Item = (Name, Value)>>(variables: Variables) -> Self {
        let convert = |(name, value): (Name, Value)| (name.into(), value.into());
        Self(variables.into_iter().map(convert).collect())
    }
}

async fn variables_of(shell: &Path) -> io::Result<Vec<(OsString, OsString)>> {
    // A process group of its own would stop zsh when the app was started in a terminal.
    let report = output_of(Command::new(shell).args(["-ilc", REPORT])).await?;
    let entries = report.split(|byte| *byte == 0).skip(1);
    let mut variables: Vec<_> = entries.filter_map(variable).collect();
    if variables.is_empty() {
        return Err(io::Error::other("it printed no variables"));
    }
    variables.retain(|(name, _)| !NOTES.iter().any(|note| name == note));
    Ok(variables)
}

fn variable(entry: &[u8]) -> Option<(OsString, OsString)> {
    let separator = entry.iter().position(|byte| *byte == b'=')?;
    let text = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
    Some((text(&entry[..separator]), text(&entry[separator + 1..])))
}

#[derive(Debug)]
pub struct EnvironmentError {
    pub shell: PathBuf,
    pub reason: io::Error,
}

impl fmt::Display for EnvironmentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "cannot read the environment of {}: {}",
            self.shell.display(),
            self.reason
        )
    }
}

impl std::error::Error for EnvironmentError {}
