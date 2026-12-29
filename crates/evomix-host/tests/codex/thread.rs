//! A thread of Codex that is already open, for cases that no recording contains.

use evomix_host::{Codex, CodexSettings, Event};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;

/// Answers the handshake, and returns what was written for it.
pub fn open(talk: &mut Talk) -> TestResult<Vec<Value>> {
    talk.receive(r#"{"id":1,"result":{}}"#);
    talk.receive(r#"{"id":2,"result":{"thread":{"id":"mine"}}}"#);
    talk.take_lines()
}

/// A session that is ready, with nothing left to read.
pub fn ready() -> TestResult<Talk> {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None);
    open(&mut talk)?;
    talk.take_events();
    Ok(talk)
}

pub fn notify(talk: &mut Talk, method: &str, params: Value) {
    talk.receive(&json!({ "method": method, "params": params }).to_string());
}

pub fn start_turn(talk: &mut Talk) {
    let params = json!({"threadId": "mine", "turn": {"id": "turn-1"}});
    notify(talk, "turn/started", params);
}

pub fn item(talk: &mut Talk, method: &str, item: Value) {
    let params = json!({"threadId": "mine", "turnId": "turn-1", "item": item});
    notify(talk, method, params);
}

pub fn delta(talk: &mut Talk, thread: &str, piece: &str) {
    let params = json!({"threadId": thread, "itemId": "message-1", "delta": piece});
    notify(talk, "item/agentMessage/delta", params);
}

pub fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

pub fn failed(message: &str) -> Event {
    Event::Failed(message.to_owned())
}
