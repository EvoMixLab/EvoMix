use std::fmt;
use std::path::{Path, PathBuf};

use sqlx::migrate::MigrateError;

/// Why the database cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// Another host has the database open.
    InUse { path: PathBuf },
    /// A newer version of EvoMix has changed the database.
    Newer { path: PathBuf },
    /// The file is not a database, or parts of it are broken.
    Damaged { path: PathBuf, reason: String },
    /// Anything else, such as a full disk or a missing permission.
    Failed { path: PathBuf, reason: String },
    /// The session has no request with this number, because no event with it asks anything.
    NoRequest { number: u64 },
    /// What an agent did could not be stored, and so the host has stopped it. Only those who wait for
    /// its events get this, with the reason.
    Unsaved(Box<StoreError>),
    /// A copy that cannot be removed. Its record has gone already, so it is no longer in a message.
    Removal { path: PathBuf, reason: String },
    /// What earlier hosts have left could not be looked for, so nothing has been removed.
    Leftovers(Box<StoreError>),
    /// The session has been deleted. An identifier that no session ever had gets this too.
    Gone,
}

/// Why pieces of deleted sessions can still be in the gaps of the database file. The next start tries
/// again to remove them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TracesError {
    /// The disk has only `free` bytes left, and writing the file anew takes more.
    NoRoom {
        needed: u64,
        free: u64,
    },
    Store(StoreError),
}

impl StoreError {
    pub(crate) fn failed(path: &Path, reason: impl fmt::Display) -> Self {
        Self::Failed {
            path: path.to_owned(),
            reason: reason.to_string(),
        }
    }

    pub(super) fn from_sqlite(path: &Path, error: sqlx::Error) -> Self {
        let code = error.as_database_error().and_then(|error| error.code());
        // The lowest byte is the primary result code: 11 is SQLITE_CORRUPT, 26 is SQLITE_NOTADB.
        match code.and_then(|code| code.parse::<u32>().ok()) {
            Some(code) if matches!(code & 0xff, 11 | 26) => Self::Damaged {
                path: path.to_owned(),
                reason: error.to_string(),
            },
            _ => Self::failed(path, error),
        }
    }

    pub(super) fn from_migration(path: &Path, error: MigrateError) -> Self {
        match error {
            MigrateError::VersionMissing(_) => Self::Newer {
                path: path.to_owned(),
            },
            MigrateError::Execute(error) | MigrateError::ExecuteMigration(error, _) => {
                Self::from_sqlite(path, error)
            }
            error => Self::failed(path, error),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse { path } => {
                write!(formatter, "{} is in use by another EvoMix", path.display())
            }
            Self::Newer { path } => write!(
                formatter,
                "{} was written by a newer version of EvoMix",
                path.display()
            ),
            Self::Damaged { path, reason } => {
                write!(formatter, "{} is damaged: {reason}", path.display())
            }
            Self::Failed { path, reason } => {
                write!(formatter, "cannot use {}: {reason}", path.display())
            }
            Self::NoRequest { number } => {
                write!(formatter, "there is no request with number {number}")
            }
            Self::Removal { path, reason } => {
                write!(formatter, "cannot remove {}: {reason}", path.display())
            }
            Self::Leftovers(reason) => reason.fmt(formatter),
            Self::Unsaved(reason) => reason.fmt(formatter),
            Self::Gone => formatter.write_str("the session has been deleted"),
        }
    }
}

impl std::error::Error for StoreError {}

impl fmt::Display for TracesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoom { needed, free } => write!(
                formatter,
                "the disk needs {needed} free bytes and has only {free}"
            ),
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for TracesError {}

impl From<StoreError> for TracesError {
    fn from(failure: StoreError) -> Self {
        Self::Store(failure)
    }
}
