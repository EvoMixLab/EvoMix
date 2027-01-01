//! The terminal of an agent: its emulator, the limits on what a program may do, and the screen that
//! views draw.

mod above;
mod filter;
mod frames;
pub(crate) mod input;
mod lines;
#[cfg(test)]
mod made_up;
mod screen;
mod waiting;

pub use screen::Screen;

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
