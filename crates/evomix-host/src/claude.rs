//! Claude Code, through the lines of JSON that it reads and writes in its `stream-json` mode.

mod lines;
mod reading;
mod unreadable;

use serde_json::{Value, json};
use uuid::Uuid;

use self::reading::Reading;
use crate::{Agent, Event, Setup, Step, Version};

/// Marks the answer that says that Claude Code can work.
const INITIALIZE: &str = "evomix-initialize";

/// Claude Code, with the login and the settings that the person already has. If
/// `ANTHROPIC_API_KEY` is set, Claude Code uses that key instead of the login.
///
/// Supported: 2.1.309 or later, the first that says what each turn used, subagents included.
/// Checked with 2.1.309 and 2.1.358.
pub struct ClaudeCode {
    model: Option<String>,
    permission_mode: Option<PermissionMode>,
    /// The identifier of the session, which we choose for a new one.
    session: String,
    reading: Reading,
}

/// What Claude Code may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Default,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
    BypassPermissions,
}

impl PermissionMode {
    /// The name in Claude Code's own list of modes, which is what it is given.
    fn name(self) -> &'static str {
        match self {
            Self::Default => "manual",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::DontAsk => "dontAsk",
            Self::BypassPermissions => "bypassPermissions",
        }
    }

    /// Claude Code reports `manual` by its older name, `default`.
    fn reported_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            _ => self.name(),
        }
    }

    fn is_reported_as(self, reported: &str) -> bool {
        reported == self.reported_name() || reported == self.name()
    }
}

impl ClaudeCode {
    /// Without a model or a permission mode, the person's own settings decide.
    pub fn new(model: Option<String>, permission_mode: Option<PermissionMode>) -> Self {
        Self {
            model,
            permission_mode,
            session: Uuid::new_v4().to_string(),
            reading: Reading::default(),
        }
    }

    fn other_mode(&self, mode: &str) -> Option<Event> {
        let asked = self
            .permission_mode
            .filter(|asked| !asked.is_reported_as(mode))?
            .reported_name();
        let message = format!("Claude Code runs in the permission mode {mode}, not in {asked}");
        Some(Event::Failed(message))
    }

    /// Claude Code replaces a retired model without a word. Only full names can be compared,
    /// because it reports `opus`, for example, as the full name of a model.
    fn other_model(&self, model: &str) -> Option<Event> {
        let asked = self.model.as_deref()?;
        // Not every version reports the mark of the long context window.
        let same = asked.trim_end_matches("[1m]") == model.trim_end_matches("[1m]");
        if same || !asked.starts_with("claude-") {
            return None;
        }
        let message = format!("Claude Code runs the model {model}, not {asked}");
        Some(Event::Failed(message))
    }
}

impl Agent for ClaudeCode {
    const PROGRAM: &'static str = "claude";
    const LOWEST_VERSION: Version = Version::new(2, 1, 309);

    fn arguments(&self, setup: &Setup) -> Vec<String> {
        let mut arguments = vec![
            "--print",
            "--verbose",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            // Nobody can answer a permission question yet, so whatever would ask is refused.
            "--permission-prompts",
            "none",
        ];
        if let Some(model) = &self.model {
            arguments.extend(["--model", model]);
        }
        if let Some(mode) = self.permission_mode {
            arguments.extend(["--permission-mode", mode.name()]);
        }
        match &setup.resume {
            Some(session) => arguments.extend(["--resume", session]),
            None => arguments.extend(["--session-id", &self.session]),
        }
        arguments.into_iter().map(ToOwned::to_owned).collect()
    }

    fn start(&mut self, setup: &Setup) -> Step {
        if let Some(session) = &setup.resume {
            self.session.clone_from(session);
        }
        say(&json!({
            "type": "control_request",
            "request_id": INITIALIZE,
            "request": {"subtype": "initialize"},
        }))
    }

    fn send(&mut self, message: &str) -> Step {
        say(&json!({"type": "user", "message": {"role": "user", "content": message}}))
    }

    fn receive(&mut self, line: &str) -> Step {
        self.read(line)
    }
}

/// One line for Claude Code to read.
fn say(line: &Value) -> Step {
    Step {
        lines: vec![line.to_string()],
        ..Step::default()
    }
}
