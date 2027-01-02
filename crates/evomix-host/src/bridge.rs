//! Claude Code through the ACP server of this crate, which exchanges one JSON-RPC message per line.

mod failures;
mod message;
mod notices;
mod open;
mod prompts;
mod requests;
mod updates;

use std::collections::{HashMap, VecDeque};
use std::ops::RangeInclusive;
use std::path::PathBuf;

use serde_json::Value;

use self::message::Incoming;
use self::open::Stage;
use self::prompts::Prompt;
use self::requests::Requests;
use crate::answer::Answer;
use crate::{Agent, AgentKind, Event, Part, Setup, Step, Version};

/// Claude Code, as the client of one session of the ACP server.
#[derive(Default)]
pub struct ClaudeCode {
    folder: PathBuf,
    resume: Option<String>,
    model: Option<String>,
    is_manual: bool,
    stage: Stage,
    /// The number of the last request that EvoMix has sent.
    last_id: u64,
    /// The texts that wait for their answer, the oldest first.
    prompts: VecDeque<Prompt>,
    /// Set once a text has been dropped. Nothing is told about the texts after it.
    dropped: bool,
    /// Whether work that Claude Code started by itself is running.
    own_work: bool,
    /// That Claude Code has ended. The prompt that waits for its answer tells it, unless its own error says more.
    end: Option<String>,
    answer: Answer,
    /// The tool calls that have not ended, each with the file that it changes if it completes.
    calls: HashMap<String, Option<PathBuf>>,
    requests: Requests,
}

impl ClaudeCode {
    /// The host calls `start` before anything else.
    pub fn new() -> Self {
        Self::default()
    }

    /// Goes on with a session in the manual mode, whatever the mode was before. Otherwise Claude Code
    /// would still allow all changes to files if a person has done that once.
    pub fn in_manual_mode(self) -> Self {
        Self {
            is_manual: true,
            ..self
        }
    }

    fn read(&mut self, line: &str) -> Step {
        match message::parse(line) {
            Some(Incoming::Answer { id, outcome }) => self.answered(&id, outcome),
            Some(Incoming::Request { id, method, params }) => self.asked(id, &method, params),
            Some(Incoming::Notice { method, params }) => self.notice(&method, &params),
            None => Step {
                events: vec![Event::Failed(failures::unreadable(line))],
                ..Step::default()
            },
        }
    }

    fn answered(&mut self, id: &Value, outcome: Result<Value, Value>) -> Step {
        let request = id.as_u64();
        match (request, &self.stage) {
            (Some(open::INITIALIZE), Stage::Initializing) => self.initialized(outcome),
            (Some(open::OPEN), Stage::Opening) => self.opened(outcome),
            (Some(request), Stage::Open(_)) => match self.take_prompt(request) {
                Some(prompt) => self.prompt_answered(prompt, outcome),
                None => unknown_answer(),
            },
            _ => unknown_answer(),
        }
    }

    /// A notification is left out before the session is open, and when it is for another session.
    fn notice(&mut self, method: &str, params: &Value) -> Step {
        let Stage::Open(session) = &self.stage else {
            return Step::default();
        };
        let is_other = params["sessionId"]
            .as_str()
            .is_some_and(|other| other != session.as_str());
        if is_other {
            return Step::default();
        }
        match method {
            "_evomix/message_taken" => self.message_taken(),
            "_evomix/own_work" => self.own_work(params),
            "_evomix/problem" => self.problem(params),
            "$/cancel_request" => self.cancelled(params),
            "session/update" => self.update(params),
            _ => Step::default(),
        }
    }

    /// Adds what the session says at the end of a turn or after a failure. Claude Code waits when no
    /// prompt and no work of its own is left, and a dropped text silences the texts after it.
    fn close(&mut self, mut step: Step) -> Step {
        self.dropped |= step.start_again;
        if self.prompts.is_empty() && !self.own_work {
            let over = self.requests.end_turn();
            step.lines.extend(over.lines);
            // These come first, because nothing may be open when Claude Code waits.
            step.events.splice(0..0, over.events);
            step.events.push(Event::Waiting);
        }
        step
    }

    /// For a failure that the session does not get over by itself: it has to start again.
    fn start_again(&mut self, reason: String) -> Step {
        let step = Step {
            events: vec![Event::Failed(reason)],
            start_again: true,
            ..Step::default()
        };
        self.close(step)
    }
}

/// An answer that no request of EvoMix waits for. The session says so and goes on.
fn unknown_answer() -> Step {
    Step {
        events: vec![Event::Failed(failures::UNKNOWN_ANSWER.to_owned())],
        ..Step::default()
    }
}

impl Agent for ClaudeCode {
    const KIND: AgentKind = AgentKind::ClaudeCode;
    const PROGRAM: &'static str = "claude";
    const LOWEST_VERSION: Version = Version::new(2, 1, 335);
    const TAKES_MESSAGES_WHILE_WORKING: bool = false;
    /// Claude Code takes longer texts than this. It is the limit of Codex, so people meet the same one everywhere.
    const LONGEST_TEXT: usize = 1 << 20;
    const TAKES_REASONS: bool = true;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, setup: &Setup) -> Step {
        self.begin(setup)
    }

    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        let session = match &self.stage {
            Stage::Open(session) => Some(session.clone()),
            _ => None,
        };
        match session {
            Some(session) => self.prompt(session, messages, &prompts::text_of(input)),
            None => self.start_again(failures::NOT_OPEN.to_owned()),
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let step = self.read(line);
        self.answer.end_at(&step);
        step
    }

    fn answer(&mut self, request: &str, answer: &evomix_protocol::Answer) -> Step {
        self.decide(request, answer)
    }
}
