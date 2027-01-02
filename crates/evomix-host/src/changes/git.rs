use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::{env, fmt, io};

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
    environment: Environment,
}

impl Git {
    /// The first `git` in the folders of `PATH`, as a shell would find it. None from `root` counts, because
    /// an agent that works there could have written it.
    pub async fn find(environment: Environment, root: &Path) -> Result<Self, GitError> {
        let path = find::path_of(&environment, root).await?;
        let version = find::version_of(&path, &environment).await?;
        if version < LOWEST {
            return Err(GitError::TooOld {
                path,
                found: version,
            });
        }
        Ok(Self { path, environment })
    }

    pub fn path(&self) -> &Path {
        &self.path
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
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the snapshots of issue #15 come next")
    )]
    pub(super) fn command(&self, store: &Path, root: Option<&Path>) -> Command {
        let mut command = without_variables(&self.path, &self.environment);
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
        let mut command = without_variables(&self.path, &self.environment);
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
        // Some settings count only for files in certain folders.
        command.arg("-C").arg(&root.folder);
        // Without this, Git would also look for a repository in the folders around.
        let own = root.git.as_ref().map(|git| git.own.as_path());
        let own = own.unwrap_or(Path::new("/dev/null"));
        command.arg(with_path("--git-dir=", own));
        command
    }
}

fn without_variables(git: &Path, environment: &Environment) -> Command {
    let mut command = Command::new(git);
    // The folder in which the host was started can be gone.
    command.current_dir("/").env_clear().env("LC_ALL", "C");
    if let Some(folders) = environment.get("PATH") {
        command.env("PATH", absolute(folders));
    }
    command
}

/// Leaves out folders such as `bin`. They would be those of the repository, because Git works there.
fn absolute(folders: &OsStr) -> OsString {
    let folders = env::split_paths(folders).filter(|folder| folder.is_absolute());
    env::join_paths(folders).unwrap_or_default()
}

fn with_path(option: &str, path: &Path) -> OsString {
    let mut argument = OsString::from(option);
    argument.push(path);
    argument
}

/// Runs it to its end. `input` goes to its standard input.
pub(super) async fn run(
    name: &'static str,
    mut command: Command,
    input: Vec<u8>,
) -> Result<Ended, GitError> {
    let ended = answer_to(&mut command, input)
        .await
        .map_err(|error| GitError::from_system(name, &error))?;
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
            Self::TimedOut => formatter.write_str("git took too long"),
        }
    }
}

impl std::error::Error for GitError {}

#[cfg(test)]
mod tests;
