//! Codex through `codex app-server`, which exchanges one JSON message per line.

mod asks;
mod calls;
mod changes;
mod given;
mod hook;
mod input;
mod items;
mod message;
mod models;
mod notice;
mod request;

use std::ops::RangeInclusive;
use std::path::PathBuf;

use evomix_protocol::Answer;
use serde_json::{Value, json};

use self::asks::{Asks, Form, INTERRUPT};
use self::message::Message;
pub(crate) use self::models::models;
use self::notice::Turns;
use crate::{Agent, AgentKind, Event, Part, Setup, Step, Version};

/// Codex, with the settings of one session.
///
/// Supported: Codex 0.160.0 and later, tested with 0.160.0, 0.170.0, 0.179.0 and 0.180.0. Release
/// 0.150.0 does not work, because it cannot resume a session without its whole history.
pub struct Codex {
    settings: CodexSettings,
    folder: PathBuf,
    resume: Option<String>,
    model: Option<String>,
    /// What Codex calls a session. None until it is open.
    thread: Option<String>,
    last_id: u64,
    turns: Turns,
    asks: Asks,
}

/// What a person chose for one session. What is left out, Codex takes from its own configuration.
#[derive(Debug, Clone, Default)]
pub struct CodexSettings {
    /// How hard the model thinks, such as `low` or `high`. Which words work depends on the model.
    pub effort: Option<String>,
    pub approval: Option<ApprovalMode>,
}

/// The three approval modes that Codex offers. EvoMix cannot show every request yet, and declines the
/// others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalMode {
    /// Codex reads, and asks before it changes anything or leaves its sandbox.
    ReadOnly,
    /// Codex works in the folder, and asks before it leaves its sandbox.
    Auto,
    /// Codex does anything without asking.
    FullAccess,
}

/// The identifiers of the two requests that open a thread. Those of turns follow them.
const INITIALIZE: u64 = 1;
const OPEN: u64 = 2;

const NOT_ENDED: &str =
    "Codex could not end its turn.\nStop the agent, and then send a message to go on.";

impl Codex {
    pub fn new(settings: CodexSettings) -> Self {
        Self {
            settings,
            folder: PathBuf::new(),
            resume: None,
            model: None,
            thread: None,
            last_id: OPEN,
            turns: Turns::default(),
            asks: Asks::default(),
        }
    }

    fn read(&mut self, line: &str) -> Step {
        let Ok(mut message) = serde_json::from_str::<Message>(line) else {
            return message::unreadable(line);
        };
        let request = message.id.as_ref().and_then(Value::as_u64);
        match (message.method.take(), request) {
            (Some(method), _) if message.id.is_some() => self.asked(&method, message),
            (Some(method), _) => {
                let over = self.asks.notice(&method, &message.params);
                let thread = self.thread.as_deref();
                let mut step = self.turns.notice(&method, message.params, thread);
                // These come first, because nothing may be open when Codex waits.
                step.events.splice(0..0, over);
                step
            }
            (None, Some(request)) => self.response(request, message),
            (None, None) => {
                let step = self.answered(&message);
                step.unwrap_or_else(|| message::unreadable(line))
            }
        }
    }

    fn asked(&mut self, method: &str, message: Message) -> Step {
        let thread = self.thread.as_deref();
        match Form::of(method, &message.params) {
            Some(form) => self.asks.asked(method, form, message, thread),
            None => request::refuse(method, &message),
        }
    }

    /// Codex answers a request that is not about a message. `None` if there was none.
    fn answered(&mut self, message: &Message) -> Option<Step> {
        let request = message.id.as_ref()?.as_str()?;
        let Some(turn) = request.strip_prefix(INTERRUPT) else {
            let thread = self.thread.as_deref();
            return self.asks.named(request, &message.result, thread);
        };
        // The turn can also have ended by itself in the meantime.
        let error = message.error.as_ref();
        let error = error.filter(|_| self.turns.is_running(turn));
        Some(error.map_or_else(Step::default, |error| {
            message::failed(format!("{NOT_ENDED}\n{}", error.message))
        }))
    }

    fn response(&mut self, request: u64, message: Message) -> Step {
        match (request, message.error) {
            (INITIALIZE, None) => self.open_thread(),
            (OPEN, None) => self.thread_is_open(&message.result),
            (INITIALIZE | OPEN, Some(error)) => self.lose_thread(&error.message),
            (_, None) => self.turns.accepted(request, message.result),
            (_, Some(error)) => self.turns.refused(request, &error.message),
        }
    }

    /// Follows the answer to `initialize`.
    fn open_thread(&mut self) -> Step {
        let Some(folder) = self.folder.to_str() else {
            return self.lose_thread("The name of the folder is not valid UTF-8.");
        };
        let mut params = json!({ "cwd": folder });
        let mut method = "thread/start";
        if let Some(thread) = &self.resume {
            method = "thread/resume";
            params["threadId"] = json!(thread);
            params["excludeTurns"] = json!(true);
        }
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        if let Some(mode) = self.settings.approval {
            let (approval_policy, sandbox) = mode.policies();
            params["approvalPolicy"] = json!(approval_policy);
            params["sandbox"] = json!(sandbox);
        }
        let initialized = json!({ "method": "initialized" }).to_string();
        Step {
            lines: vec![initialized, message::request(OPEN, method, &params)],
            ..Step::default()
        }
    }

    fn thread_is_open(&mut self, result: &Value) -> Step {
        let Some(thread) = result["thread"]["id"].as_str() else {
            return self.lose_thread("Codex did not say which session it has opened.");
        };
        self.thread = Some(thread.to_owned());
        let session = thread.to_owned();
        message::reported(vec![Event::Ready { session }])
    }

    fn lose_thread(&self, error: &str) -> Step {
        let advice = match self.resume {
            Some(_) => {
                "Codex cannot go on with this session.\n\
                 Send the message again, or start a new session."
            }
            None => {
                "Codex cannot start a session.\nFix the cause, and then send the message again."
            }
        };
        self.turns.start_again(format!("{advice}\n{error}"))
    }
}

impl ApprovalMode {
    /// When Codex asks, and what its sandbox allows.
    fn policies(self) -> (&'static str, &'static str) {
        match self {
            Self::ReadOnly => ("on-request", "read-only"),
            Self::Auto => ("on-request", "workspace-write"),
            Self::FullAccess => ("never", "danger-full-access"),
        }
    }
}

impl Agent for Codex {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "codex";
    const LOWEST_VERSION: Version = Version::new(0, 160, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = true;
    /// `MAX_USER_INPUT_TEXT_CHARS` in the source of Codex.
    const LONGEST_TEXT: usize = 1 << 20;
    const TAKES_REASONS: bool = false;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        vec!["app-server".to_owned()]
    }

    fn start(&mut self, setup: &Setup) -> Step {
        self.folder.clone_from(&setup.folder);
        self.resume.clone_from(&setup.resume);
        self.model.clone_from(&setup.model);
        let hello = message::request(INITIALIZE, "initialize", &message::introduction());
        Step {
            lines: vec![hello],
            ..Step::default()
        }
    }

    /// The text joins the running turn, if there is one. Codex names it by its last number when it
    /// adds it to its conversation.
    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        let Some(thread) = &self.thread else {
            let reason = "Codex has not opened a session yet.\nSend the message again.";
            return self.turns.start_again(reason.to_owned());
        };
        self.last_id += 1;
        let name = messages.end().to_string();
        self.turns.sent(messages, self.last_id);
        let input = input::items(input);
        let mut params = json!({ "threadId": thread, "clientUserMessageId": name, "input": input });
        if let Some(effort) = &self.settings.effort {
            params["effort"] = json!(effort);
        }
        Step {
            lines: vec![message::request(self.last_id, "turn/start", &params)],
            ..Step::default()
        }
    }

    fn answer(&mut self, request: &str, answer: &Answer) -> Step {
        let mut step = self.asks.answer(request, answer);
        if let Answer::Refuse { goes_on: false, .. } = answer {
            // If no turn runs, none will end, and the host would wait for that.
            step.events.extend(self.turns.waiting());
        }
        step
    }

    fn receive(&mut self, line: &str) -> Step {
        let mut step = self.read(line);
        self.asks.told(&step);
        self.turns.answer.end_at(&step);
        let begins = |event: &Event| matches!(event, Event::ToolStarted { .. });
        if step.events.iter().any(begins) {
            step.events.extend(self.turns.waiting_after_turn());
        }
        step
    }
}
