//! Runs coding agents as programs of their own, and stores their sessions. It has no user
//! interface.

pub mod acp;
mod agent;
mod answer;
mod attachments;
mod bridge;
#[doc(hidden)]
pub mod changes;
mod claude_code;
#[doc(hidden)]
pub mod claude_pty;
mod claude_trust;
mod codex;
mod conversation;
mod disk;
mod environment;
mod host;
mod message;
mod output;
mod process;
mod program;
mod pty;
mod running;
mod server;
mod session;
mod store;
pub mod terminal;
mod watcher;

pub use agent::{Agent, Counts, Part, Setup, Step};
pub use attachments::{AttachError, Source, Uncleaned, Unsendable};
pub use bridge::ClaudeCode;
pub use claude_code::ClaudeCode as ClaudeCodeDriver;
pub use claude_trust::{ClaudeTrust, ClaudeTrustError, trust_in_claude_code};
pub use codex::Codex;
pub use environment::{Environment, EnvironmentError};
pub use evomix_protocol::{
    AgentKind, Attachment, AttachmentCopy, AttachmentKind, Choices, Event, MessageId, Mode,
    SessionEvent, SessionId, SessionState, SessionSummary, UsedMode, Uses,
};
pub use host::{
    AgentReport, AgentStatus, AnswerError, ChooseError, Host, Model, ModelsError, NotOffered,
    NotTrusted, RenameError, SendError, StartError, TrustError,
};
#[doc(hidden)]
pub use process::Process;
pub use program::{Program, ProgramError};
#[doc(hidden)]
pub use pty::Pty;
pub use semver::Version;
pub use session::NewSession;
#[doc(hidden)]
pub use session::Session;
pub(crate) use session::Start;
pub use store::{Store, StoreError};
