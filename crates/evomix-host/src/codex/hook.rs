//! The hooks that people set up in their settings of Codex.

use serde::Deserialize;

/// A hook has run.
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

impl HookParams {
    /// The turn in which the hook has blocked a text, and what a person should know about that.
    pub fn blocked(self) -> Option<(String, String)> {
        let Run {
            event_name,
            status,
            entries,
        } = self.run;
        if event_name != "userPromptSubmit" || !["blocked", "stopped"].contains(&status.as_str()) {
            return None;
        }
        let mut reason = "A hook in your Codex settings has blocked the message.\n\
            Change the message or the hook."
            .to_owned();
        let mut entries = entries.into_iter();
        if let Some(said) =
            entries.rfind(|entry| ["feedback", "stop"].contains(&entry.kind.as_str()))
        {
            reason = format!("{reason}\n{}", said.text);
        }
        Some((self.turn_id?, reason))
    }
}
