//! The whole app without a window: its screens, the host, and stand-ins for a person's shell and
//! agents.

mod conversation;
mod leaving;
mod new_session;
mod opening;
mod renaming;
mod requests;
#[path = "../../../../../crates/evomix-host/tests/stand-in/mod.rs"]
mod stand_in;
mod world;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
