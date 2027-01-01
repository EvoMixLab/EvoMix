use std::collections::HashMap;

use serde_json::{Value, json};

/// How the subagents are called, by their threads. Codex only tells when EvoMix asks.
#[derive(Default)]
pub struct Names(HashMap<String, Option<String>>);

impl Names {
    pub fn of(&self, thread: &str) -> Option<&str> {
        self.0.get(thread)?.as_deref()
    }

    /// The line that asks who this is. `None` if Codex has been asked already. The thread names the
    /// request, so that the answer says whom it is about.
    pub fn ask(&mut self, thread: &str) -> Option<String> {
        if self.0.contains_key(thread) {
            return None;
        }
        self.0.insert(thread.to_owned(), None);
        let params = json!({ "threadId": thread, "includeTurns": false });
        let line = json!({ "id": thread, "method": "thread/read", "params": params });
        Some(line.to_string())
    }

    /// Reads the answer. `false` if EvoMix has not asked for this.
    pub fn answered(&mut self, thread: &str, answer: &Value) -> bool {
        let Some(name) = self.0.get_mut(thread) else {
            return false;
        };
        // Without any name, the thread still tells one subagent from another.
        *name = Some(named(&answer["thread"]).unwrap_or(thread).to_owned());
        true
    }
}

/// Newer models name a subagent after its task, and then talk about it under this name. Codex gives
/// all of them a nickname.
fn named(thread: &Value) -> Option<&str> {
    let path = thread["source"]["subAgent"]["thread_spawn"]["agent_path"].as_str();
    let task = path.and_then(|path| path.rsplit('/').next());
    let names = [
        task,
        thread["agentNickname"].as_str(),
        thread["agentRole"].as_str(),
    ];
    names.into_iter().flatten().find(|name| !name.is_empty())
}
