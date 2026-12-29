//! Runs coding agents as programs of their own, and stores their sessions. It has no user
//! interface.

mod agent;
pub mod claude_pty;
mod codex;
mod conversation;
mod environment;
mod output;
mod process;
mod program;
mod session;
mod store;
mod watcher;

pub use agent::{Agent, Setup, Step};
pub use codex::{ApprovalMode, Codex, CodexSettings};
pub use environment::{Environment, EnvironmentError};
pub use evomix_protocol::{Event, MessageId, SessionEvent, SessionId};
pub use process::{End, Process, Streams, Terminal};
pub use program::{Program, ProgramError};
pub use semver::Version;
pub use session::{SendError, Session, StartError};
pub use store::{Store, StoreError, StoredSession};
