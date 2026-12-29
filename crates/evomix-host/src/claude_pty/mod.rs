//! Driving an interactive Claude Code through a pseudo terminal.
//!
//! Nothing here knows about ACP or the rest of EvoMix. Each part is a small piece that the adapter
//! needs, so that it can be tested on its own.

pub mod lines;
pub mod pairing;
pub mod permission;
pub mod transcript;
pub mod turn;
