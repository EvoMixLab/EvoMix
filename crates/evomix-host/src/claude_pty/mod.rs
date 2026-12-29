//! Driving an interactive Claude Code through a pseudo terminal.
//!
//! Nothing here speaks ACP or knows the rest of EvoMix: the parts name ACP's stop reasons and
//! option identifiers where the adapter needs them, and each part can be tested on its own.

mod jsonl;
pub mod lines;
pub mod pairing;
pub mod permission;
pub mod transcript;
pub mod turn;
