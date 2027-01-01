//! The hooks that people set up in their settings of Codex.

use serde::Deserialize;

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
