use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::{fmt, io};

use tokio::process::Command;

use super::Root;
use crate::output::{Ended, answer_to};
use crate::{Environment, Version};

mod find;

/// The first with variables that turn off a person's own settings.
const LOWEST: Version = Version::new(2, 32, 0);

/// No settings, no questions, no connections, and names that are only names.
const VARIABLES: [(&str, &str); 9] = [
    ("HOME", "/var/empty"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_NO_LAZY_FETCH", "1"),
    // Before 2.45, this is what keeps a clone without all contents from connecting.
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_LITERAL_PATHSPECS", "1"),
];

/// How Git notices that a file has changed, and that it starts no program for it.
const OPTIONS: [&str; 9] = [
    // Otherwise 2.43 to 2.45 take the attributes of the last commit in a bare store.
    "attr.tree=",
    "core.fileMode=true",
    "core.trustctime=true",
    "core.checkStat=default",
    // Before 2.36, even `false` is the name of a program.
    "core.fsmonitor=",
    "core.untrackedCache=false",
    "core.hooksPath=/dev/null",
    "core.fsync=none",
    "core.protectHFS=true",
];

/// The person's own `git`.
#[derive(Debug, Clone)]
pub struct Git {
    path: PathBuf,
    version: Version,
    /// Where it finds other programs.
    folders: OsString,
    environment: Environment,
}

impl Git {
    /// The first `git` in the folders of `PATH`, as a shell would find it. None from `root` counts, because
    /// an agent that works there could have written it.
    pub async fn find(environment: Environment, root: &Path) -> Result<Self, GitError> {
        let folders = find::outside(&environment, root).await?;
        let path = find::path_of(&folders, root).await?;
        let version = find::version_of(&path, &folders).await?;
        if version < LOWEST {
            return Err(GitError::TooOld {
                path,
                found: version,
            });
        }
        Ok(Self {
            path,
            version,
            folders,
            environment,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether many contents need only one pack, and one time to wait for the disk.
    pub(super) fn stores_many_at_once(&self) -> bool {
        self.version >= Version::new(2, 37, 0)
    }

    /// What a variable of the person says.
    pub(super) fn variable(&self, name: &str) -> Option<&OsStr> {
        self.environment.get(name)
    }

    /// With the store as its repository, and with nothing of the settings of the person and the
    /// repository. Without `root` it works on stored contents alone. Of all attributes, only those in
    /// `info/attributes` of the store count then, if the store was made with `git init --bare`. In another
    /// one, a stored `.gitattributes` would hide from people what an agent has changed.
    ///
    /// Submodules have settings of their own, which can name a program. So `status`, `diff`, `diff-files` and
    /// `diff-index` need `--ignore-submodules=all`, and no setting replaces it. Nothing keeps `add` out.
    pub(super) fn command(&self, store: &Path, root: Option<&Path>) -> Command {
        let mut command = without_variables(&self.path, &self.folders);
        command.envs(VARIABLES);
        command.arg("-C").arg(root.unwrap_or(store));
        command.arg(with_path("--git-dir=", store));
        if let Some(root) = root {
            command.arg(with_path("--work-tree=", root));
        }
        for option in OPTIONS {
            command.args(["-c", option]);
        }
        command
    }

    /// With the settings of the person, and of the repository in this folder. Only for `config --list`
    /// and `rev-parse`, which never start a program.
    pub(super) fn reading(&self, root: &Root) -> Command {
        let mut command = without_variables(&self.path, &self.folders);
        command.envs([
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_ALLOW_PROTOCOL", ""),
        ]);
        // No others, because one like `GIT_DIR` would lead to another repository.
        for name in [
            "HOME",
            "XDG_CONFIG_HOME",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_SYSTEM",
        ] {
            if let Some(value) = self.variable(name) {
                command.env(name, value);
            }
        }
        // Some settings count only for certain folders or repositories, and `.git` can be a link.
        command.arg("-C").arg(&root.folder);
        // Without this, Git would also look for a repository in the folders around.
        command.arg(match root.git {
            Some(_) => "--git-dir=.git",
            None => "--git-dir=/dev/null",
        });
        command
    }
}

fn without_variables(git: &Path, folders: &OsStr) -> Command {
    let mut command = Command::new(git);
    // The folder in which the host was started can be gone.
    command.current_dir("/").env_clear().env("LC_ALL", "C");
    command.env("PATH", folders);
    command
}

fn with_path(option: &str, path: &Path) -> OsString {
    let mut argument = OsString::from(option);
    argument.push(path);
    argument
}

/// Runs it to its end, also if that is an error. `input` goes to its standard input.
pub(super) async fn ended(
    name: &'static str,
    mut command: Command,
    input: Vec<u8>,
) -> Result<Ended, GitError> {
    let ended = answer_to(&mut command, input).await;
    ended.map_err(|error| GitError::from_system(name, &error))
}

/// Runs it, and returns what it has printed if it has succeeded.
pub(super) async fn run(
    name: &'static str,
    command: Command,
    input: Vec<u8>,
) -> Result<Ended, GitError> {
    let ended = ended(name, command, input).await?;
    if ended.status.success() {
        return Ok(ended);
    }
    let mut reason = ended.last_errors();
    if reason.is_empty() {
        reason = ended.status.to_string();
    }
    Err(failed(name, reason))
}

pub(super) fn failed(command: &'static str, reason: String) -> GitError {
    GitError::Failed { command, reason }
}

/// Why there is no snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    Missing,
    TooOld {
        path: PathBuf,
        found: Version,
    },
    /// What it was asked for, and the end of what it or the system said.
    Failed {
        command: &'static str,
        reason: String,
    },
    /// A file or a folder that EvoMix cannot use. The text names it.
    Disk(String),
    TimedOut,
}

impl GitError {
    pub(super) fn from_system(command: &'static str, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::TimedOut => Self::TimedOut,
            _ => failed(command, error.to_string()),
        }
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => {
                let places = "not in the PATH, or only in the folder of the session";
                write!(formatter, "git is not installed, {places}")
            }
            Self::TooOld { path, found } => write!(
                formatter,
                "{} is version {found}, and EvoMix needs {LOWEST} or later",
                path.display()
            ),
            Self::Failed { command, reason } => write!(formatter, "git {command} failed: {reason}"),
            Self::Disk(reason) => formatter.write_str(reason),
            Self::TimedOut => formatter.write_str("git took too long"),
        }
    }
}

impl std::error::Error for GitError {}

#[cfg(test)]
mod tests;
