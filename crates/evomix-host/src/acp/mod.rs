//! ACP v1 protocol server, HTTP hook receiver and permission handling for Claude Code.

#![forbid(unsafe_code)]

pub mod driver;
pub mod hooks;
pub mod pairing;
pub mod permissions;
pub mod settings;
pub mod token;
mod tool_format;
pub mod tools;
pub mod turn;

mod agent_end;
mod capabilities;
mod error;
mod fault_notice;
mod hook_events;
mod hook_ingress;
mod hook_overflow;
mod hook_replies;
pub mod hook_types;
mod late_orphans;
mod outbound_budget;
pub mod outgoing;
mod permission_channel;
mod permission_decisions;
mod permission_flow;
mod permission_options;
mod permission_race;
mod prompt;
pub(crate) mod prompt_rules;
mod retired;
mod router;
mod router_requests;
mod session;
mod session_entry;
mod session_parts;
mod session_setup;
pub mod transport;
mod work_folder;

pub use agent_end::AgentEnd;
pub use capabilities::{ClientForms, initialize_response};
pub use driver::{
    BoxFuture, CreatedSession, Driver, DriverError, DriverErrorKind, DriverSession, LoadedSession,
    SessionSpec, TerminalAnswer, TerminalQuestion, TerminalQuestions,
};
pub use hook_types::{
    HookEvent, HookEventSender, HookEventStream, InterruptHook, MessageDisplayHook,
    PermissionDeniedHook, PermissionRequestHook, PostToolUseFailureHook, PostToolUseHook,
    PreToolUseHook, SessionStartHook, StopFailureHook, StopHook, SubagentStartHook,
    SubagentStopHook, UserPromptSubmitHook, hook_event_channel,
};
pub use hooks::{HookReceiver, HookReceiverConfig};
pub use outgoing::{OwnWorkEnd, UpdateSender, UpdateSink};
pub use permissions::PermissionChannel;
pub use router::{AcpServer, AcpServerConfig};
pub use tools::ToolHandle;
pub use turn::{TurnEndSignal, TurnOutcome};
