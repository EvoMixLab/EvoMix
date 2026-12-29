//! Codex through `codex app-server`, which exchanges one JSON message per line.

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
    thread: Thread,
    last_id: u64,
    turns: Turns,
}

/// What a person chose for one session. What is left out, Codex takes from its own configuration.
#[derive(Debug, Clone, Default)]
pub struct CodexSettings {
    pub model: Option<String>,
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
    /// Messages wait here until the thread is open.
    Opening(Vec<String>),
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
            thread: Thread::Opening(Vec::new()),
            last_id: OPEN,
            turns: Turns::default(),
        }
    }

    fn response(&mut self, message: Message) -> Step {
        let error = message.error.map(|error| error.message);
        match (message.id.as_ref().and_then(Value::as_u64), error) {
            (Some(INITIALIZE), None) => self.open_thread(),
            (Some(INITIALIZE | OPEN), Some(error)) => self.lose_thread(&error),
            (Some(OPEN), None) => self.thread_is_open(&message.result),
            (_, Some(error)) => self.turns.refused(&error),
            _ => Step::default(),
        }
    }

    /// Follows the answer to `initialize`.
    fn open_thread(&mut self) -> Step {
        let Some(folder) = self.folder.to_str() else {
            return self.lose_thread("the name of the folder is not valid UTF-8");
        };
        let mut params = json!({ "cwd": folder });
        let mut method = "thread/start";
        if let Some(thread) = &self.resume {
            method = "thread/resume";
            params["threadId"] = json!(thread);
            params["excludeTurns"] = json!(true);
        }
        if let Some(model) = &self.settings.model {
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
            return self.lose_thread("its answer names no thread");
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
            for message in waiting {
                step.lines.push(self.turn(&thread, &message));
            }
        }
        step
    }

    /// Without a thread nothing can be done, so every message gets the reason, and then Codex waits.
    fn lose_thread(&mut self, error: &str) -> Step {
        let action = match self.resume {
            Some(_) => "resume this session",
            None => "start a session",
        };
        let reason = format!("Codex cannot {action}: {error}");
        let lost = Thread::Lost(reason.clone());
        let mut step = message::failed(reason.clone());
        if let Thread::Opening(waiting) = std::mem::replace(&mut self.thread, lost) {
            for _ in waiting {
                step.events
                    .extend([Event::Failed(reason.clone()), Event::Waiting]);
            }
        }
        step
    }

    /// The line that gives Codex a message. It joins the running turn, if there is one.
    fn turn(&mut self, thread: &str, message: &str) -> String {
        self.last_id += 1;
        let input = json!([{ "type": "text", "text": message }]);
        let mut params = json!({ "threadId": thread, "input": input });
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

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        vec!["app-server".to_owned()]
    }

    /// Codex can be configured to give its commands only a part of its environment. Two gaps remain: an
    /// `include_only` in that configuration still removes the variables, and MCP servers never get them.
    fn arguments_to_pass_on(&self, variables: &[(&str, &str)]) -> Vec<String> {
        let set = |(name, value): &(&str, &str)| {
            let value = Value::from(*value);
            let setting = format!("shell_environment_policy.set.{name}={value}");
            ["-c".to_owned(), setting]
        };
        variables.iter().flat_map(set).collect()
    }

    fn start(&mut self, setup: &Setup) -> Step {
        self.folder.clone_from(&setup.folder);
        self.resume.clone_from(&setup.resume);
        let client = json!({ "name": "evomix", "title": "EvoMix",
            "version": env!("CARGO_PKG_VERSION") });
        let params = json!({ "clientInfo": client });
        Step {
            lines: vec![message::request(INITIALIZE, "initialize", &params)],
            ..Step::default()
        }
    }

    fn send(&mut self, message: &str) -> Step {
        let thread = match &mut self.thread {
            Thread::Opening(waiting) => {
                waiting.push(message.to_owned());
                return Step::default();
            }
            Thread::Lost(reason) => {
                let mut step = message::failed(reason.clone());
                step.events.push(Event::Waiting);
                return step;
            }
            Thread::Open(thread) => thread.clone(),
        };
        Step {
            lines: vec![self.turn(&thread, message)],
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let Some(message) = message::read(line) else {
            let start: String = line.chars().take(200).collect();
            return message::failed(format!("Codex wrote a line that is not a message: {start}"));
        };
        match &message.method {
            Some(method) if message.id.is_some() => request::refuse(method, &message),
            Some(method) => {
                let thread = match &self.thread {
                    Thread::Open(thread) => Some(thread.as_str()),
                    _ => None,
                };
                self.turns.notice(method, message.params, thread)
            }
            None => self.response(message),
        }
    }
}
