//! What the app gets from `Host`, with stand-ins for a person's shell and agents.

mod agents;
mod models;
#[path = "../stand-in/mod.rs"]
mod stand_in;
mod support;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
