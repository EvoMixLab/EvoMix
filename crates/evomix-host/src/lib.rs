//! Runs coding agents as programs of their own. It has no user interface.

mod agent;
mod claude;
mod codex;
mod conversation;
mod environment;
mod output;
mod process;
mod program;
mod session;

pub use agent::{Agent, Setup, Step};
pub use claude::{ClaudeCode, PermissionMode};
pub use codex::{ApprovalMode, Codex, CodexSettings};
pub use environment::{Environment, EnvironmentError};
pub use program::{Program, ProgramError};
pub use semver::Version;
pub use session::{Event, Session, SessionOver, StartError};
