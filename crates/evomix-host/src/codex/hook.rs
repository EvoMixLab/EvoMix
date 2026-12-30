//! The hooks that people set up in their settings of Codex.

use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::Event;

const ONE: &str = "A hook in your Codex settings has blocked the message.\n\
    Change the message or the hook.";
const SEVERAL: &str = "A hook in your Codex settings has blocked several messages.\n\
    Codex got them as one text. Send them one by one, or change the hook.";

/// A hook has begun or is done.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookParams {
    turn_id: Option<String>,
    run: Run,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    event_name: String,
    status: String,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    kind: String,
    text: String,
}

/// What a hook does with a text for Codex.
pub enum Hook {
    /// It begins to look at the next text of this turn.
    Begins(String),
    /// It is done with the text. If it has blocked it, this is what it says about that.
    IsDone(Option<String>),
}

impl HookParams {
    /// None for a hook that looks at something else.
    pub fn on_text(self) -> Option<Hook> {
        if self.run.event_name != "userPromptSubmit" {
            return None;
        }
        match self.run.status.as_str() {
            "running" => self.turn_id.map(Hook::Begins),
            "blocked" | "stopped" => Some(Hook::IsDone(Some(said(self.run.entries)))),
            _ => Some(Hook::IsDone(None)),
        }
    }
}

fn said(entries: Vec<Entry>) -> String {
    let is_reason = |entry: &Entry| ["feedback", "stop"].contains(&entry.kind.as_str());
    let reason = entries.into_iter().find(is_reason);
    reason.map(|entry| entry.text).unwrap_or_default()
}

/// A hook has blocked the text with these messages, and said this.
pub fn blocked(messages: &RangeInclusive<u64>, said: &str) -> Event {
    let (first, through) = (*messages.start(), *messages.end());
    let mut reason = if first == through { ONE } else { SEVERAL }.to_owned();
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
