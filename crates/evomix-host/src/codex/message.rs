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

pub fn read(line: &str) -> Option<Message> {
    let message: Message = serde_json::from_str(line).ok()?;
    (message.id.is_some() || message.method.is_some()).then_some(message)
}

pub fn request(id: u64, method: &str, params: &Value) -> String {
    json!({ "id": id, "method": method, "params": params }).to_string()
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
