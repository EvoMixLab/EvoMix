//! Reading Claude Code's transcript and the text around it, without a process.
//!
//! Nothing here speaks ACP or knows the rest of EvoMix; each part can be tested on its own.

mod blocks;
mod jsonl;
pub mod lines;
pub mod pasted;
pub mod pty;
pub mod transcript;
mod unreadable;
