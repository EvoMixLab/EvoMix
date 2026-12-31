//! The terminal of an agent. So far only the limits on what a program may do with its output.

mod filter;
mod strings;

/// What the program has reported about its state (OSC 7501).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportedState {
    Idle,
    Working,
    Done,
    Error,
    Blocked(Option<BlockedBy>),
}

/// What a blocked program waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedBy {
    Permission,
    Question,
    SignIn,
}
