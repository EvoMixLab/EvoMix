use std::path::{Path, PathBuf};
use std::{fmt, io};

use evomix_protocol::Misfit;

use crate::{AgentKind, StoreError, Unsendable};

/// Why a session has not begun. Nothing of it is stored.
#[derive(Debug)]
pub enum StartError {
    /// The folder that the agent should work in cannot be opened.
    Folder {
        path: PathBuf,
        reason: io::Error,
    },
    /// Nobody has said yes to the folder.
    NotTrusted(NotTrusted),
    NotOffered(NotOffered),
    /// The agent does not take that many characters.
    TooLong,
    Attachments(Unsendable),
    /// There is another session with this identifier.
    Reused,
    Store(StoreError),
}

/// Why a message was not accepted. It is not stored.
#[derive(Debug)]
pub enum SendError {
    /// The agent has to be started again, and nobody has said yes to the folder to which the path of
    /// the session leads now.
    NotTrusted(NotTrusted),
    /// The agent has begun to work by itself since somebody has chosen other values, and would do this
    /// with the old ones.
    AtWork,
    /// The agent does not take that many characters.
    TooLong,
    Attachments(Unsendable),
    /// The identifier already names another message, which has this number.
    Reused {
        number: u64,
    },
    Store(StoreError),
}

/// Why a choice was not taken. Everything stays as it was.
#[derive(Debug)]
pub enum ChooseError {
    /// An answer is running.
    AtWork,
    NotOffered(NotOffered),
    /// A value that was chosen can only be replaced by another one. What would count without one depends
    /// on the agent and on what has happened in the session.
    NoDefault,
    Store(StoreError),
}

/// A value that the agent does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotOffered {
    pub agent: AgentKind,
    /// What it is, such as `mode plan`.
    pub value: String,
}

/// A folder that a person has to be asked about before an agent may start in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotTrusted {
    /// The path without symbolic links. A person should see it, and `Host::trust` takes it.
    pub folder: PathBuf,
    /// The root of the Git repository around it, if that is another folder.
    pub repository: Option<PathBuf>,
}

/// Why a yes to a folder was not kept.
#[derive(Debug)]
pub enum TrustError {
    Folder { path: PathBuf, reason: io::Error },
    Store(StoreError),
}

/// Why a session keeps the title that it has.
#[derive(Debug)]
pub enum RenameError {
    /// The new one has more characters than this.
    TooLong {
        allowed: usize,
    },
    Store(StoreError),
}

/// Why an answer was not taken. It is not stored.
#[derive(Debug)]
pub enum AnswerError {
    /// The request is not open any more. A number that names no request of the session is one too.
    Settled,
    /// The answer does not fit the request. The misfits say which parts do not.
    Unfit(Vec<Misfit>),
    Store(StoreError),
}

fn cannot_open(
    formatter: &mut fmt::Formatter<'_>,
    folder: &Path,
    reason: &io::Error,
) -> fmt::Result {
    write!(
        formatter,
        "cannot open the folder {}: {reason}",
        folder.display()
    )
}

impl fmt::Display for NotTrusted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "nobody has said yes to {}",
            self.folder.display()
        )
    }
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder { path, reason } => cannot_open(formatter, path, reason),
            Self::NotTrusted(asked) => asked.fmt(formatter),
            Self::NotOffered(value) => value.fmt(formatter),
            Self::TooLong => formatter.write_str("the message is too long for the agent"),
            Self::Attachments(reason) => reason.fmt(formatter),
            Self::Reused => formatter.write_str("another session has this identifier"),
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for StartError {}

impl From<NotOffered> for StartError {
    fn from(value: NotOffered) -> Self {
        Self::NotOffered(value)
    }
}

impl From<StoreError> for StartError {
    fn from(failure: StoreError) -> Self {
        Self::Store(failure)
    }
}

/// The first message of a session can be refused like any other.
impl From<SendError> for StartError {
    fn from(error: SendError) -> Self {
        match error {
            SendError::NotTrusted(asked) => Self::NotTrusted(asked),
            // An agent that is at work has a session already.
            SendError::AtWork => Self::Reused,
            SendError::TooLong => Self::TooLong,
            SendError::Attachments(reason) => Self::Attachments(reason),
            SendError::Reused { .. } => Self::Reused,
            SendError::Store(failure) => Self::Store(failure),
        }
    }
}

impl fmt::Display for SendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTrusted(asked) => asked.fmt(formatter),
            Self::AtWork => formatter.write_str("the agent has begun to work again"),
            Self::TooLong => formatter.write_str("the message is too long for the agent"),
            Self::Attachments(reason) => reason.fmt(formatter),
            Self::Reused { number } => {
                write!(formatter, "message {number} already has this identifier")
            }
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for SendError {}

impl From<StoreError> for SendError {
    fn from(failure: StoreError) -> Self {
        Self::Store(failure)
    }
}

impl From<Unsendable> for SendError {
    fn from(reason: Unsendable) -> Self {
        Self::Attachments(reason)
    }
}

impl fmt::Display for ChooseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AtWork => formatter.write_str("the agent is working"),
            Self::NotOffered(value) => value.fmt(formatter),
            Self::NoDefault => formatter.write_str("a chosen value can only be replaced"),
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for ChooseError {}

impl From<NotOffered> for ChooseError {
    fn from(value: NotOffered) -> Self {
        Self::NotOffered(value)
    }
}

impl From<StoreError> for ChooseError {
    fn from(failure: StoreError) -> Self {
        Self::Store(failure)
    }
}

impl fmt::Display for NotOffered {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} has no {}", self.agent.name(), self.value)
    }
}

impl fmt::Display for TrustError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder { path, reason } => cannot_open(formatter, path, reason),
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for TrustError {}

impl fmt::Display for RenameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { allowed } => {
                write!(formatter, "the title has more than {allowed} characters")
            }
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for RenameError {}

impl fmt::Display for AnswerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settled => formatter.write_str("the request is not open any more"),
            Self::Unfit(_) => formatter.write_str("the answer does not fit the request"),
            Self::Store(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for AnswerError {}
