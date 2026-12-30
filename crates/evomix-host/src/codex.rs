//! Codex through `codex app-server`, which exchanges one JSON message per line.

mod answer;
mod given;
mod items;
mod message;
mod notice;
mod request;

use std::path::PathBuf;

use serde_json::{Value, json};

use self::message::Message;
use self::notice::Turns;
use crate::{Agent, Event, Setup, Step, Version};

/// Codex, with the settings of one session.
///
/// Supported: Codex 0.160.0 and later, tested with 0.160.0, 0.170.0, 0.179.0 and 0.180.0. Release
/// 0.150.0 does not work, because it cannot resume a session without its whole history.
pub struct Codex {
    settings: CodexSettings,
    folder: PathBuf,
    resume: Option<String>,
    model: Option<String>,
    thread: Thread,
    last_id: u64,
    turns: Turns,
}

/// What a person chose for one session. What is left out, Codex takes from its own configuration.
#[derive(Debug, Clone, Default)]
pub struct CodexSettings {
    /// How hard the model thinks, such as `low` or `high`. Which words work depends on the model.
    pub effort: Option<String>,
    pub approval: Option<ApprovalMode>,
}

/// The three approval modes that Codex offers. EvoMix cannot ask yet, so what needs approval is
/// declined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalMode {
    /// Codex reads, and asks before it changes anything or leaves its sandbox.
    ReadOnly,
    /// Codex works in the folder, and asks before it leaves its sandbox.
    Auto,
    /// Codex does anything without asking.
    FullAccess,
}

/// The thread is what Codex calls a session.
enum Thread {
    /// Texts wait here with their numbers until the thread is open.
    Opening(Vec<(u64, String)>),
    Open(String),
    Lost(String),
}

/// The identifiers of the two requests that open a thread. Those of turns follow them.
const INITIALIZE: u64 = 1;
const OPEN: u64 = 2;

impl Codex {
    pub fn new(settings: CodexSettings) -> Self {
        Self {
            settings,
            folder: PathBuf::new(),
            resume: None,
            model: None,
            thread: Thread::Opening(Vec::new()),
            last_id: OPEN,
            turns: Turns::default(),
        }
    }

    fn read(&mut self, line: &str) -> Step {
        let Ok(message) = serde_json::from_str::<Message>(line) else {
            return message::unreadable(line);
        };
        let request = message.id.as_ref().and_then(Value::as_u64);
        match (&message.method, request) {
            (Some(method), _) if message.id.is_some() => request::refuse(method, &message),
            (Some(method), _) => {
                let thread = match &self.thread {
                    Thread::Open(thread) => Some(thread.as_str()),
                    _ => None,
                };
                self.turns.notice(method, message.params, thread)
            }
            (None, Some(request)) => self.response(request, message),
            (None, None) => message::unreadable(line),
        }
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
        let thread = thread.to_owned();
        let session = thread.clone();
        let mut step = Step {
            events: vec![Event::Ready { session }],
            ..Step::default()
        };
        if let Thread::Opening(waiting) =
            std::mem::replace(&mut self.thread, Thread::Open(thread.clone()))
        {
            for (number, text) in waiting {
                step.lines.push(self.turn(&thread, number, &text));
            }
        }
        step
    }

    /// Without a thread nothing can be done, so every later message gets the same reason.
    fn lose_thread(&mut self, error: &str) -> Step {
        let advice = match self.resume {
            Some(_) => {
                "Codex cannot go on with this session.\n\
                 Send the message again, or start a new session."
            }
            None => {
                "Codex cannot start a session.\nFix the cause, and then send the message again."
            }
        };
        let reason = format!("{advice}\n{error}");
        self.thread = Thread::Lost(reason.clone());
        self.turns.start_again(reason)
    }

    /// The line that gives Codex a text. It joins the running turn, if there is one. Codex names the
    /// text by its number when it adds it to its conversation.
    fn turn(&mut self, thread: &str, number: u64, text: &str) -> String {
        self.last_id += 1;
        self.turns.sent(number, self.last_id);
        let input = json!([{ "type": "text", "text": text }]);
        let name = number.to_string();
        let mut params = json!({ "threadId": thread, "clientUserMessageId": name, "input": input });
        if let Some(effort) = &self.settings.effort {
            params["effort"] = json!(effort);
        }
        message::request(self.last_id, "turn/start", &params)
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
    const PROGRAM: &'static str = "codex";
    const LOWEST_VERSION: Version = Version::new(0, 160, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = true;
    /// `MAX_USER_INPUT_TEXT_CHARS` in the source of Codex.
    const LONGEST_TEXT: usize = 1 << 20;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        vec!["app-server".to_owned()]
    }

    fn start(&mut self, setup: &Setup) -> Step {
        self.folder.clone_from(&setup.folder);
        self.resume.clone_from(&setup.resume);
        self.model.clone_from(&setup.model);
        let client = json!({ "name": "evomix", "title": "EvoMix",
            "version": env!("CARGO_PKG_VERSION") });
        let params = json!({ "clientInfo": client });
        Step {
            lines: vec![message::request(INITIALIZE, "initialize", &params)],
            ..Step::default()
        }
    }

    fn send(&mut self, number: u64, text: &str) -> Step {
        let thread = match &mut self.thread {
            Thread::Opening(waiting) => {
                waiting.push((number, text.to_owned()));
                return Step::default();
            }
            Thread::Lost(reason) => return self.turns.start_again(reason.clone()),
            Thread::Open(thread) => thread.clone(),
        };
        Step {
            lines: vec![self.turn(&thread, number, text)],
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let step = self.read(line);
        self.turns.answer.end_at(&step);
        step
    }
}
