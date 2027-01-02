use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Event, Step};

/// A request or a notification has a method, and a request or a response has an identifier.
#[derive(Deserialize)]
pub struct Message {
    pub id: Option<Value>,
    pub method: Option<String>,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub result: Value,
    pub error: Option<ResponseError>,
}

#[derive(Deserialize)]
pub struct ResponseError {
    pub message: String,
}

pub fn request(id: impl Into<Value>, method: &str, params: &Value) -> String {
    json!({ "id": id.into(), "method": method, "params": params }).to_string()
}

/// What Codex learns about EvoMix with `initialize`. Without the first capability, Codex leaves out
/// the additional rights of a command. Without the second one, it refuses what a company wants to
/// decide on, and nobody is asked.
pub fn introduction() -> Value {
    let version = env!("CARGO_PKG_VERSION");
    json!({
        "clientInfo": { "name": "evomix", "title": "EvoMix", "version": version },
        "capabilities": { "experimentalApi": true, "requiredHumanApproval": true },
    })
}

pub fn not_a_message(line: &str) -> String {
    let start: String = line.chars().take(200).collect();
    format!("Codex wrote a line that is not a message: {start}")
}

pub fn unreadable(line: &str) -> Step {
    failed(not_a_message(line))
}

pub fn reported(events: Vec<Event>) -> Step {
    Step {
        events,
        ..Step::default()
    }
}

pub fn failed(reason: String) -> Step {
    reported(vec![Event::Failed(reason)])
}
