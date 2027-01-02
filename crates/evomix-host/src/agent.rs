use std::ops::RangeInclusive;
use std::path::PathBuf;

use crate::{AgentKind, Choices, Event, Mode, Uses, Version};
use evomix_protocol::{Answer, Request};

/// The most bytes that a request of an agent can have in its stored form.
pub(crate) const LARGEST_REQUEST: usize = 32 << 20;

/// The bytes that a request takes in its stored form. A form that cannot be written cannot be stored
/// either, so it counts as too big.
pub(crate) fn stored_len(request: &Request) -> usize {
    serde_json::to_string(request).map_or(usize::MAX, |form| form.len())
}

/// One kind of agent: its program, and the lines that it reads and writes.
///
/// It does no input or output of its own, so that a test can play back a recorded session.
///
/// What the host relies on:
///
/// - A run begins with [`Event::Ready`], or with [`Event::Failed`] and [`Event::Waiting`] when the
///   agent cannot open its session. Every run uses the choices of its [`Setup`], also when it resumes.
/// - `Waiting` comes once, when no turn runs any more and the agent has dealt with every text that it
///   got. Only the host itself reports [`Event::Message`] and how a run has ended.
/// - The first line of `Failed` says what is wrong. Then follows what to do, and then what the agent
///   said.
/// - The conversation shows the messages of the agent as one answer until a tool call, `Failed`,
///   `Waiting` or a text that the agent has taken ends it. Within an answer, every message but the
///   first begins with an empty line.
/// - Tool calls that run at the same time have different identifiers.
/// - [`Event::Taken`] has the last number of a text that the agent has added to its conversation. It
///   comes before the first event of the answer.
/// - [`Event::Blocked`] has the numbers of a text that a hook in the person's settings, or a rule of
///   the agent itself, keeps from the agent, and a reason like that of `Failed`.
/// - If the agent drops a text for any other reason, it sets [`Step::start_again`]. From then on, it
///   tells nothing about the texts after that one.
pub trait Agent: Send + 'static {
    const KIND: AgentKind;
    /// What people type in a terminal to start it.
    const PROGRAM: &'static str;
    const LOWEST_VERSION: Version;
    /// Whether it takes a text while it works on another one.
    const TAKES_MESSAGES_WHILE_WORKING: bool;
    /// The most characters that it takes in one text, with the paths of attachments.
    const LONGEST_TEXT: usize;
    /// Whether a refusal can have a reason. If not, the host sends the reason as a message.
    const TAKES_REASONS: bool;
    /// The modes that a person can choose, the most careful one first.
    const MODES: &'static [Mode];
    /// The levels of effort, the lowest one first. None if they depend on the model.
    const EFFORTS: Option<&'static [&'static str]>;

    fn arguments(&self, setup: &Setup) -> Vec<String>;

    /// What to say first.
    fn start(&mut self, setup: &Setup) -> Step;

    /// Passes on a text from a person, with what was attached. It has the messages with these numbers
    /// in the session. The last one grows from text to text, and names the text.
    ///
    /// Of each message, the pictures come first, then the files, and then what was written. A text
    /// never follows another one.
    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step;

    /// Takes what a person has chosen. The host calls it only while the agent waits.
    fn choose(&mut self, choices: &Choices) -> Counts;

    /// Whether it works on something. It can begin by itself, and think for a long time before its
    /// first event.
    fn is_at_work(&self) -> bool;

    /// Reads a line that the agent wrote.
    fn receive(&mut self, line: &str) -> Step;

    /// Passes on the answer to the open request with this identifier. The host stores the answer
    /// before it calls this.
    fn answer(&mut self, request: &str, answer: &Answer) -> Step;
}

/// From when on an agent works with what a person has chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counts {
    Already,
    WithNextText,
    /// The agent cannot take it otherwise.
    AfterNewStart,
}

/// A hook of the person's settings has blocked the messages with these numbers. What it said is
/// left out when it is empty.
pub(crate) fn blocked(agent: AgentKind, messages: &RangeInclusive<u64>, said: &str) -> Event {
    let (first, through) = (*messages.start(), *messages.end());
    let name = agent.name();
    let mut reason = if first == through {
        format!(
            "A hook in your {name} settings has blocked the message.\nChange the message or the hook."
        )
    } else {
        format!(
            "A hook in your {name} settings has blocked several messages.\n\
             {name} got them as one text. Send them one by one, or change the hook."
        )
    };
    if !said.is_empty() {
        reason.push('\n');
        reason.push_str(said);
    }
    Event::Blocked {
        first,
        through,
        reason,
    }
}

/// What an agent says when its adapter does not take answers yet. It fails, so that nobody takes the
/// answer for passed on.
pub(crate) fn answers_unsupported(agent: AgentKind) -> Step {
    Step {
        events: vec![Event::Failed(format!(
            "{} does not take answers yet.\nThe answer was not passed on.",
            agent.name()
        ))],
        ..Step::default()
    }
}

/// A piece of what an agent gets from a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// The path of a picture that every agent takes.
    Picture(String),
    /// The path of any other file, or of a folder with a slash at the end.
    File(String),
}

/// Where an agent works, which earlier session it goes on with, and what a person chose for it.
#[derive(Debug, Clone)]
pub struct Setup {
    pub folder: PathBuf,
    /// The identifier from [`Event::Ready`].
    pub resume: Option<String>,
    pub choices: Choices,
}

/// What follows from a message or a line.
#[derive(Debug, Default)]
pub struct Step {
    /// Lines for the agent to read.
    pub lines: Vec<String>,
    pub events: Vec<Event>,
    /// Everything that the agent has told of its settings, when some of it is new.
    pub uses: Option<Box<Uses>>,
    /// It has to be started again before it can go on. Saying so once is enough: the host stops it as
    /// soon as it waits.
    pub start_again: bool,
}
