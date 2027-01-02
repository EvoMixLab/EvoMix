use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::{env, fmt, io};

use tokio::process::Command;

use crate::output::output_of;
use crate::{Agent, Environment, Version};

/// An installed agent that EvoMix can work with.
#[derive(Debug, Clone)]
pub struct Program {
    pub path: PathBuf,
    pub version: Version,
    pub(crate) environment: Environment,
}

impl Program {
    /// Finds an agent as the user's shell would, and checks its version.
    pub async fn find<A: Agent>(environment: Environment) -> Result<Self, ProgramError> {
        Self::find_named(A::PROGRAM, A::LOWEST_VERSION, environment).await
    }

    /// Finds a program by the name people type in a terminal, and checks its version.
    pub(crate) async fn find_named(
        name: &'static str,
        lowest: Version,
        environment: Environment,
    ) -> Result<Self, ProgramError> {
        let folders = environment.get("PATH").unwrap_or_default();
        let Some(path) = find_in(folders, name).await else {
            return Err(ProgramError::Missing { name });
        };
        match version_of(environment.command(&path).arg("--version")).await {
            Ok(found) if found < lowest => Err(ProgramError::TooOld {
                path,
                found,
                lowest,
            }),
            Ok(version) => Ok(Self {
                path,
                version,
                environment,
            }),
            Err(reason) => Err(ProgramError::NoVersion { path, reason }),
        }
    }

    pub(crate) fn command(&self) -> Command {
        self.environment.command(&self.path)
    }

    /// A program the caller has already found, with the environment it was found in.
    pub(crate) fn found(path: PathBuf, version: Version, environment: Environment) -> Self {
        Self {
            path,
            version,
            environment,
        }
    }
}

pub(crate) async fn find_in(folders: &OsStr, name: &str) -> Option<PathBuf> {
    // The program starts in another folder, where a relative path would lead elsewhere.
    for folder in env::split_paths(folders).filter(|folder| folder.is_absolute()) {
        let path = folder.join(name);
        if let Ok(file) = tokio::fs::metadata(&path).await
            && file.is_file()
            && file.permissions().mode() & 0o111 != 0
        {
            return Some(path);
        }
    }
    None
}

async fn version_of(command: &mut Command) -> io::Result<Version> {
    let output = output_of(command).await?;
    let text = String::from_utf8_lossy(&output);
    // Enough to show what came instead of a version.
    let start = || text.trim().chars().take(200).collect::<String>();
    let version = text
        .split_whitespace()
        .find_map(|word| Version::parse(word).ok());
    version.ok_or_else(|| io::Error::other(format!("it printed {:?}", start())))
}

#[derive(Debug)]
pub enum ProgramError {
    Missing {
        name: &'static str,
    },
    TooOld {
        path: PathBuf,
        found: Version,
        lowest: Version,
    },
    NoVersion {
        path: PathBuf,
        reason: io::Error,
    },
}

impl fmt::Display for ProgramError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { name } => write!(formatter, "{name} is not in the PATH"),
            Self::TooOld {
                path,
                found,
                lowest,
            } => write!(
                formatter,
                "{} is version {found}, and EvoMix needs {lowest} or later",
                path.display()
            ),
            Self::NoVersion { path, reason } => {
                write!(formatter, "{} has no version: {reason}", path.display())
            }
        }
    }
}

impl std::error::Error for ProgramError {}
