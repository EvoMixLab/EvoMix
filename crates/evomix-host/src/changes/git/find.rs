use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fmt, io};

use tokio::fs;
use tokio::process::Command;
use tokio::task::spawn_blocking;

use super::{GitError, failed, without_variables};
use crate::changes::roots::leads_through;
use crate::output::{answer_to, answer_within};
use crate::program::find_in;
use crate::{Environment, Version};

/// At its first start, the `git` of macOS looks for the developer tools. On a busy computer, that has taken more
/// than the ten seconds which are enough for everything else.
const FIRST_START: Duration = Duration::from_secs(30);

/// What macOS has in the place of Git until somebody installs the developer tools.
const PLACEHOLDER: &str = "/usr/bin/git";

pub(super) async fn path_of(environment: &Environment, root: &Path) -> Result<PathBuf, GitError> {
    let folders = environment.get("PATH").unwrap_or_default();
    for folder in env::split_paths(folders) {
        if let Some(git) = find_outside(root, folder.as_os_str(), "git").await?
            && !is_placeholder(&git, folders, root).await?
        {
            return Ok(git);
        }
    }
    Err(GitError::Missing)
}

/// Goes on behind a program to which the way leads through `root`.
async fn find_outside(
    root: &Path,
    folders: &OsStr,
    name: &str,
) -> Result<Option<PathBuf>, GitError> {
    for folder in env::split_paths(folders) {
        let Some(path) = find_in(folder.as_os_str(), name).await else {
            continue;
        };
        let (program, root) = (path.clone(), root.to_owned());
        let asked = spawn_blocking(move || leads_through(&program, &root)).await;
        let leads_through = asked.map_err(io::Error::from).flatten();
        if !leads_through.map_err(|error| no_version(&path, &error))? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Whether this only offers to install Git, which opens a dialog.
async fn is_placeholder(git: &Path, folders: &OsStr, root: &Path) -> Result<bool, GitError> {
    if !cfg!(target_os = "macos")
        || fs::canonicalize(git).await.ok().as_deref() != Some(Path::new(PLACEHOLDER))
    {
        return Ok(false);
    }
    let Some(select) = find_outside(root, folders, "xcode-select").await? else {
        return Ok(true);
    };
    let mut command = Command::new(&select);
    // Without other variables, because they can lead to other tools.
    command.env_clear().env("PATH", folders).arg("-p");
    let ended = answer_to(&mut command, Vec::new()).await;
    let ended = ended.map_err(|error| no_version(&select, &error))?;
    // Without the tools, it prints nothing.
    let tools = OsStr::from_bytes(ended.output.trim_ascii_end());
    let are_there = fs::metadata(tools).await.is_ok_and(|tools| tools.is_dir());
    Ok(!are_there)
}

pub(super) async fn version_of(git: &Path, environment: &Environment) -> Result<Version, GitError> {
    let mut command = without_variables(git, environment);
    command.arg("--version");
    let printed = match answer_within(FIRST_START, &mut command, Vec::new()).await {
        Ok(ended) if ended.status.success() => ended.output,
        Ok(ended) => return Err(no_version(git, &ended.failure())),
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            return Err(no_version(git, &"it took too long"));
        }
        Err(error) => return Err(no_version(git, &error)),
    };
    let text = String::from_utf8_lossy(&printed);
    version_in(&text).ok_or_else(|| {
        let start: String = text.trim().chars().take(200).collect();
        no_version(git, &format!("it printed {start:?}"))
    })
}

/// Names the program, because it can be another one than the person believes.
fn no_version(program: &Path, reason: &dyn fmt::Display) -> GitError {
    failed("--version", format!("{}: {reason}", program.display()))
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
