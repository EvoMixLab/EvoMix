//! The terminal of an agent: its emulator, the limits on what a program may do, the screen that
//! views draw, and what people type.

mod above;
mod error;
mod filter;
mod frames;
pub(crate) mod input;
mod lines;
#[cfg(test)]
mod made_up;
mod queue;
mod reports;
mod screen;
mod size;
mod waiting;

pub use error::{Ended, InputError};
pub use reports::{BlockedBy, Reported, ReportedState};
pub use screen::Screen;
