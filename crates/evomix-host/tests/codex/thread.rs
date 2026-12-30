//! A thread of Codex that is already open, for cases that no recording contains.

use evomix_host::{Codex, CodexSettings, Event};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;

/// What people read when Codex has left out a message.
pub const DROPPED: &str = "Codex did not take the message.\nSend the message again.";

/// Answers the handshake, and returns what was written for it.
pub fn open(talk: &mut Talk) -> TestResult<Vec<Value>> {
    talk.receive(r#"{"id":1,"result":{}}"#);
    talk.receive(r#"{"id":2,"result":{"thread":{"id":"mine"}}}"#);
    talk.take_lines()
}

/// A session that is ready, with nothing left to read.
pub fn ready() -> TestResult<Talk> {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None, None);
    open(&mut talk)?;
    talk.take_events();
    Ok(talk)
}

pub fn notify(talk: &mut Talk, method: &str, params: Value) {
    talk.receive(&json!({ "method": method, "params": params }).to_string());
}

pub fn start_turn(talk: &mut Talk, turn: &str) {
    let params = json!({"threadId": "mine", "turn": {"id": turn}});
    notify(talk, "turn/started", params);
}

pub fn end_turn(talk: &mut Talk, turn: &str) {
    let params = json!({"threadId": "mine", "turn": {"id": turn, "status": "completed"}});
    notify(talk, "turn/completed", params);
}

pub fn fail_turn(talk: &mut Talk, turn: &str, error: &Value) {
    let turn = json!({"id": turn, "status": "failed", "error": error});
    let params = json!({"threadId": "mine", "turn": turn});
    notify(talk, "turn/completed", params);
}

/// Codex accepts a message, and names the turn that it belongs to. The first one is request 3.
pub fn accept(talk: &mut Talk, request: u64, turn: &str) {
    talk.receive(&json!({"id": request, "result": {"turn": {"id": turn}}}).to_string());
}

pub fn refuse(talk: &mut Talk, request: u64, reason: &str) {
    let error = json!({"code": -32600, "message": reason});
    talk.receive(&json!({"id": request, "error": error}).to_string());
}

/// Codex adds the message with this number to its conversation.
pub fn note(talk: &mut Talk, number: u64, turn: &str) {
    let message = json!({"type": "userMessage", "id": "item-1", "clientId": number.to_string(),
        "content": []});
    let params = json!({"threadId": "mine", "turnId": turn, "item": message});
    notify(talk, "item/started", params.clone());
    notify(talk, "item/completed", params);
}

/// A hook looks at the next message of this turn.
pub fn hook(talk: &mut Talk, turn: &str, status: &str, entries: &Value) {
    hooks(talk, turn, &[(status, entries)]);
}

/// All hooks begin to look at the next message of this turn before the first of them has a result.
pub fn hooks(talk: &mut Talk, turn: &str, results: &[(&str, &Value)]) {
    let running = results
        .iter()
        .map(|_| ("hook/started", "running", json!([])));
    let done = results
        .iter()
        .map(|(status, entries)| ("hook/completed", *status, Value::clone(entries)));
    for (method, status, entries) in running.chain(done) {
        let run = json!({"eventName": "userPromptSubmit", "status": status, "entries": entries});
        let params = json!({"threadId": "mine", "turnId": turn, "run": run});
        notify(talk, method, params);
    }
}

/// Codex gets its first message, which is request 3, and begins a turn with it.
pub fn first_message(talk: &mut Talk) {
    talk.send("one");
    accept(talk, 3, "turn-1");
    start_turn(talk, "turn-1");
    note(talk, 1, "turn-1");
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
