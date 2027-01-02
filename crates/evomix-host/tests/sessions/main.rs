//! What the app gets from `Host`, with stand-ins for a person's shell and agents.

mod agents;
mod attachments;
mod claude;
mod claude_asks;
mod deleted;
mod failures;
mod fresh_start;
mod going_on;
mod models;
#[path = "../stand-in/mod.rs"]
mod stand_in;
mod start;
mod support;
mod trust;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
