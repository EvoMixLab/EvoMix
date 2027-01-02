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
mod settings;

use std::ops::RangeInclusive;
use std::path::PathBuf;

use evomix_protocol::Answer;
use serde_json::{Value, json};

use self::asks::{Asks, INTERRUPT};
use self::message::Message;
pub(crate) use self::models::models;
use self::notice::Turns;
use self::settings::Settings;
use crate::{Agent, AgentKind, Choices, Counts, Event, Mode, Part, Setup, Step, Version};

/// Codex, for one session.
///
/// Supported: Codex 0.160.0 and later, tested with 0.160.0, 0.170.0, 0.179.0 and 0.180.0. What people
/// choose was only tested with 0.179.0. Release 0.150.0 does not work, because it cannot resume a session
/// without its whole history.
#[derive(Default)]
pub struct Codex {
    settings: Settings,
    folder: PathBuf,
    resume: Option<String>,
    /// What Codex calls a session. None until it is open.
    thread: Option<String>,
    last_id: u64,
    turns: Turns,
    asks: Asks,
}

/// The identifiers of the two requests that open a thread. Those of turns follow them.
const INITIALIZE: u64 = 1;
const OPEN: u64 = 2;

const NOT_ENDED: &str =
    "Codex could not end its turn.\nStop the agent, and then send a message to go on.";

impl Codex {
    /// The host calls `start` before anything else.
    pub fn new() -> Self {
        Self::default()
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
                let uses = self.settings.notice(&method, &message.params, thread);
                let mut step = self.turns.notice(&method, message.params, thread);
                // These come first, because nothing may be open when Codex waits.
                step.events.splice(0..0, over);
                Step { uses, ..step }
            }
            (None, Some(request)) => self.response(request, message),
            (None, None) => {
                let step = self.answered(&message);
                step.unwrap_or_else(|| message::unreadable(line))
            }
        }
    }

    fn asked(&mut self, method: &str, message: Message) -> Step {
        if asks::can_be_shown(method, &message.params) {
            self.asks.asked(method, message, self.thread.as_deref())
        } else {
            request::refuse(method, &message)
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
            (_, None) => Step {
                uses: self.settings.accepted(),
                ..self.turns.accepted(request, message.result)
            },
            (_, Some(error)) => self.turns.refused(request, &error.message),
        }
    }

    /// Follows the answer to `initialize`.
    fn open_thread(&mut self) -> Step {
        let Some(folder) = self.folder.to_str() else {
            return self.lose_thread("The name of the folder is not valid UTF-8.");
        };
        // Codex already runs in the folder. If a new thread named it, Codex could note in the person's
        // settings that they trust it. An old thread would go on where it was recorded.
        let (method, mut params) = match &self.resume {
            Some(thread) => (
                "thread/resume",
                json!({ "threadId": thread, "cwd": folder, "excludeTurns": true }),
            ),
            None => ("thread/start", json!({})),
        };
        let Choices { mode, model, .. } = &self.settings.chosen;
        if let Some(model) = model {
            params["model"] = json!(model);
        }
        if let Some(mode) = *mode {
            let Some((asks, allows)) = settings::policies(mode) else {
                return self.lose_thread(&format!("Codex has no mode {}.", mode.stored()));
            };
            params["approvalPolicy"] = json!(asks);
            params["approvalsReviewer"] = json!(settings::PERSON);
            params["sandbox"] = json!(allows);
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
        Step {
            uses: self.settings.opened(result),
            ..message::reported(vec![Event::Ready { session }])
        }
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

impl Agent for Codex {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "codex";
    const LOWEST_VERSION: Version = Version::new(0, 160, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = true;
    /// `MAX_USER_INPUT_TEXT_CHARS` in the source of Codex.
    const LONGEST_TEXT: usize = 1 << 20;
    const TAKES_REASONS: bool = false;
    const MODES: &'static [Mode] = &[Mode::ReadOnly, Mode::Auto, Mode::FullAccess];
    const EFFORTS: Option<&'static [&'static str]> = None;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        vec!["app-server".to_owned()]
    }

    fn start(&mut self, setup: &Setup) -> Step {
        self.folder.clone_from(&setup.folder);
        self.resume.clone_from(&setup.resume);
        self.settings = Settings::new(setup.choices.clone());
        self.last_id = OPEN;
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
        self.settings.sent();
        let input = input::items(input);
        let mut params = json!({ "threadId": thread, "clientUserMessageId": name, "input": input });
        let Choices { model, effort, .. } = &self.settings.chosen;
        for (name, value) in [("model", model), ("effort", effort)] {
            if let Some(value) = value {
                params[name] = json!(value);
            }
        }
        Step {
            lines: vec![message::request(self.last_id, "turn/start", &params)],
            ..Step::default()
        }
    }

    /// Codex takes the model and the effort with each text, and the mode only with the thread.
    fn choose(&mut self, choices: &Choices) -> Counts {
        self.settings.choose(choices)
    }

    fn is_at_work(&self) -> bool {
        self.turns.is_at_work()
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
        let step = self.read(line);
        self.asks.told(&step);
        self.turns.answer.end_at(&step);
        step
    }
}
