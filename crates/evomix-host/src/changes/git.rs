use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::{env, fmt, io};

use tokio::fs;
use tokio::process::Command;

use crate::output::{Ended, answer_to, output_of};
use crate::program::find_in;
use crate::{Environment, Version};

/// The first with variables that turn off a person's own settings.
const LOWEST: Version = Version::new(2, 32, 0);

/// What macOS has in the place of Git until somebody installs the developer tools.
const PLACEHOLDER: &str = "/usr/bin/git";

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
const OPTIONS: [&str; 10] = [
    "core.bare=false",
    "core.fileMode=true",
    "core.trustctime=true",
    "core.checkStat=default",
    // Before 2.36, even `false` is the name of a program.
    "core.fsmonitor=",
    "core.untrackedCache=false",
    "core.hooksPath=/dev/null",
    "core.fsync=none",
    "core.protectHFS=true",
    "diff.ignoreSubmodules=all",
];

/// The person's own `git`.
#[derive(Debug, Clone)]
pub struct Git {
    path: PathBuf,
    environment: Environment,
}

impl Git {
    /// The first `git` in the folders of `PATH`, as a shell would find it.
    pub async fn find(environment: Environment) -> Result<Self, GitError> {
        let path = path_of(&environment).await.ok_or(GitError::Missing)?;
        let version = version_of(&path, &environment).await?;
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
    /// repository. Without `root` it works on stored contents alone, so no `.gitattributes` counts. Not for
    /// `add` and `diff-files`, because they look into submodules, which have settings of their own.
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

    /// With the settings of the person, and of the repository with this folder. Only for `config --list`
    /// and `rev-parse --verify HEAD`, which never start a program.
    pub(super) fn reading(&self, repository: Option<&Path>) -> Command {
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
        // Without this, Git would also look for a repository in the folders around.
        command.arg(with_path(
            "--git-dir=",
            repository.unwrap_or(Path::new("/dev/null")),
        ));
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

async fn path_of(environment: &Environment) -> Option<PathBuf> {
    let folders = environment.get("PATH")?;
    for folder in env::split_paths(folders) {
        if let Some(path) = find_in(folder.as_os_str(), "git").await
            && !is_placeholder(&path, folders).await
        {
            return Some(path);
        }
    }
    None
}

/// Whether this only offers to install Git, which opens a dialog.
async fn is_placeholder(git: &Path, folders: &OsStr) -> bool {
    if !cfg!(target_os = "macos")
        || fs::canonicalize(git).await.ok().as_deref() != Some(Path::new(PLACEHOLDER))
    {
        return false;
    }
    let Some(select) = find_in(folders, "xcode-select").await else {
        return true;
    };
    let mut command = Command::new(select);
    // With the variables of `Git::command`, because others can lead to other tools.
    command.env_clear().env("PATH", folders).arg("-p");
    let Ok(mut tools) = output_of(&mut command).await else {
        return true;
    };
    tools.truncate(tools.trim_ascii_end().len());
    let tools = fs::metadata(OsString::from_vec(tools)).await;
    !tools.is_ok_and(|tools| tools.is_dir())
}

async fn version_of(git: &Path, environment: &Environment) -> Result<Version, GitError> {
    let named = |reason| failed("--version", format!("{}: {reason}", git.display()));
    let mut command = without_variables(git, environment);
    command.arg("--version");
    let printed = match run("--version", command, Vec::new()).await {
        Err(GitError::Failed { reason, .. }) => return Err(named(reason)),
        printed => printed?.output,
    };
    let text = String::from_utf8_lossy(&printed);
    version_in(&text).ok_or_else(|| {
        let start: String = text.trim().chars().take(200).collect();
        named(format!("it printed {start:?}"))
    })
}

/// The numbers in `git version 2.39.5 (Apple Git-154)`. Some builds have only two of them.
fn version_in(text: &str) -> Option<Version> {
    let word = text
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut numbers = word.split(|sign: char| !sign.is_ascii_digit());
    let mut next = || numbers.next().and_then(|number| number.parse().ok());
    Some(Version::new(next()?, next()?, next().unwrap_or(0)))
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
            Self::Missing => formatter.write_str("git is not in the PATH"),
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
