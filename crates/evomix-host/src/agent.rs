use std::path::PathBuf;

use crate::{Event, Version};

/// One kind of agent: its program, and the lines that it reads and writes.
///
/// It does no input or output of its own, so that a test can play back a recorded session.
pub trait Agent: Send + 'static {
    /// What people type in a terminal to start it.
    const PROGRAM: &'static str;
    const LOWEST_VERSION: Version;

    fn arguments(&self, setup: &Setup) -> Vec<String>;

    /// Arguments that make the agent pass these variables on to everything that it starts, for an
    /// agent that does not always do that by itself. The host finds the programs of a session by them.
    fn arguments_to_pass_on(&self, _variables: &[(&str, &str)]) -> Vec<String> {
        Vec::new()
    }

    /// What to say first.
    fn start(&mut self, setup: &Setup) -> Step;

    /// Passes on a message from a person.
    fn send(&mut self, message: &str) -> Step;

    /// Reads a line that the agent wrote.
    fn receive(&mut self, line: &str) -> Step;
}

/// Where an agent works, and which earlier session it goes on with.
#[derive(Debug, Clone)]
pub struct Setup {
    pub folder: PathBuf,
    /// The identifier from [`Event::Ready`].
    pub resume: Option<String>,
}

/// What follows from a message or a line.
#[derive(Debug, Default)]
pub struct Step {
    /// Lines for the agent to read.
    pub lines: Vec<String>,
    pub events: Vec<Event>,
}
