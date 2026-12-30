use std::path::PathBuf;

use crate::{Event, Version};

/// One kind of agent: its program, and the lines that it reads and writes.
///
/// It does no input or output of its own, so that a test can play back a recorded session.
///
/// What the host relies on:
///
/// - A run begins with [`Event::Ready`], or with [`Event::Failed`] and [`Event::Waiting`] when the
///   agent cannot open its session. Every run uses the model of its [`Setup`], also when it resumes.
/// - `Waiting` comes once, when no turn runs any more and the agent has dealt with every text that it
///   got.
/// - The first line of `Failed` says what is wrong. Then follows what to do, and then what the agent
///   said.
/// - The conversation shows the messages of the agent as one answer until a tool call, `Failed`,
///   `Waiting` or a text that the agent has taken ends it. Within an answer, every message but the
///   first begins with an empty line.
/// - Tool calls that run at the same time have different identifiers.
/// - A text that the agent has added to its own conversation counts in [`Step::taken`]. If it drops
///   one, it sets [`Step::start_again`].
pub trait Agent: Send + 'static {
    /// What people type in a terminal to start it.
    const PROGRAM: &'static str;
    const LOWEST_VERSION: Version;
    /// Whether it takes a text while it works on another one.
    const TAKES_MESSAGES_WHILE_WORKING: bool;
    /// The most characters that it takes in one text.
    const LONGEST_TEXT: usize;

    fn arguments(&self, setup: &Setup) -> Vec<String>;

    /// What to say first.
    fn start(&mut self, setup: &Setup) -> Step;

    /// Passes on a text from a person. Its number grows from text to text, and names it. It is the one
    /// that its last message has in the session.
    fn send(&mut self, number: u64, text: &str) -> Step;

    /// Reads a line that the agent wrote.
    fn receive(&mut self, line: &str) -> Step;
}

/// Where an agent works, which earlier session it goes on with, and its model.
#[derive(Debug, Clone)]
pub struct Setup {
    pub folder: PathBuf,
    /// The identifier from [`Event::Ready`].
    pub resume: Option<String>,
    /// Without one, the agent's own configuration decides.
    pub model: Option<String>,
}

/// What follows from a message or a line.
#[derive(Debug, Default)]
pub struct Step {
    /// Lines for the agent to read.
    pub lines: Vec<String>,
    pub events: Vec<Event>,
    /// How many more texts the agent has taken into its conversation, in the order in which it got
    /// them. It says so with the first event of the answer at the latest. Texts after one that it
    /// has dropped do not count.
    pub taken: usize,
    /// It has to be started again before it can go on.
    pub start_again: bool,
}
