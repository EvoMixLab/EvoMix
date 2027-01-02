//! A bridge to Claude Code with the lines it has written and the events it has reported, for tests
//! that play the lines of both sides by hand.

use std::collections::VecDeque;

use evomix_host::{Agent, ClaudeCode, Event, Part, Setup, Step};
use evomix_protocol::Answer;
use serde_json::{Value, json};

use crate::TestResult;

/// The folder of the sessions in the tests.
pub const FOLDER: &str = "/work";
/// The identifier that Claude Code gives a new session in the tests.
pub const SESSION: &str = "s1";

#[derive(Default)]
pub struct Talk {
    bridge: ClaudeCode,
    lines: VecDeque<String>,
    events: Vec<Event>,
    /// The number of the last message, as the host counts them.
    sent: u64,
    pub start_again: bool,
}

impl Talk {
    pub fn start(resume: Option<&str>, model: Option<&str>) -> Self {
        Self::start_with(ClaudeCode::new(), resume, model)
    }

    pub fn start_with(bridge: ClaudeCode, resume: Option<&str>, model: Option<&str>) -> Self {
        let setup = Setup {
            folder: FOLDER.into(),
            resume: resume.map(str::to_owned),
            model: model.map(str::to_owned),
        };
        let mut talk = Self {
            bridge,
            ..Self::default()
        };
        let first = talk.bridge.start(&setup);
        talk.apply(first);
        talk
    }
    /// Sends one message, which gets the next number.
    pub fn send(&mut self, text: &str) {
        self.send_together(&[text]);
    }
    /// Sends messages that have waited, as one text with an empty line between them.
    pub fn send_together(&mut self, texts: &[&str]) {
        let first = self.sent + 1;
        self.sent += texts.len() as u64;
        let step = self
            .bridge
            .send(first..=self.sent, &[Part::Text(texts.join("\n\n"))]);
        self.apply(step);
    }
    /// Sends one message made of these parts, such as files with the text.
    pub fn send_parts(&mut self, parts: &[Part]) {
        self.sent += 1;
        let step = self.bridge.send(self.sent..=self.sent, parts);
        self.apply(step);
    }
    pub fn receive(&mut self, line: impl ToString) {
        let step = self.bridge.receive(&line.to_string());
        self.apply(step);
    }
    /// The person decides about a request.
    pub fn decide(&mut self, request: &str, answer: &Answer) {
        let step = self.bridge.answer(request, answer);
        self.apply(step);
    }
    fn apply(&mut self, step: Step) {
        self.lines.extend(step.lines);
        self.start_again |= step.start_again;
        self.events.extend(step.events);
    }
    /// The lines that the bridge has written and that nobody has read yet.
    pub fn take_lines(&mut self) -> TestResult<Vec<Value>> {
        let mut parsed = Vec::new();
        for line in self.lines.drain(..) {
            parsed.push(serde_json::from_str(&line)?);
        }
        Ok(parsed)
    }
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    pub fn answer(&mut self, id: u64, result: Value) {
        self.receive(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }
    pub fn fail(&mut self, id: u64, error: Value) {
        self.receive(json!({"jsonrpc": "2.0", "id": id, "error": error}));
    }
    pub fn notify(&mut self, method: &str, params: Value) {
        self.receive(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }
    /// Claude Code updates the answer of the session.
    pub fn update(&mut self, update: Value) {
        let params = json!({"sessionId": SESSION, "update": update});
        self.notify("session/update", params);
    }
    pub fn stop(&mut self, id: u64, reason: &str) {
        self.answer(id, json!({"stopReason": reason}));
    }
    /// Claude Code has taken the last message of the text that is on its way.
    pub fn taken(&mut self) {
        self.notify("_evomix/message_taken", json!({"sessionId": SESSION}));
    }
}

pub fn prompt(id: u64, text: &str) -> Value {
    let block = json!({"type": "text", "text": text});
    let params = json!({"sessionId": SESSION, "prompt": [block]});
    json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": params})
}

/// A new session that is open, with nothing left to read.
pub fn ready() -> TestResult<Talk> {
    let mut talk = Talk::start(None, None);
    talk.take_lines()?;
    talk.answer(1, json!({"protocolVersion": 1}));
    talk.take_lines()?;
    talk.answer(2, json!({"sessionId": SESSION}));
    talk.take_lines()?;
    talk.take_events();
    Ok(talk)
}

pub fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

pub fn failed(message: &str) -> Event {
    Event::Failed(message.to_owned())
}

pub fn chunk(message: Option<&str>, piece: &str) -> Value {
    let mut chunk = json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": piece},
    });
    if let Some(message) = message {
        chunk["messageId"] = json!(message);
    }
    chunk
}

pub fn tool_call(id: &str, name: &str, input: Value) -> Value {
    json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "title": format!("Run {name}"),
        "name": name,
        "kind": "execute",
        "status": "pending",
        "rawInput": input,
    })
}

pub fn tool_update(id: &str, status: &str, content: Value, raw_output: Value) -> Value {
    json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "status": status,
        "content": content,
        "rawOutput": raw_output,
    })
}

pub fn text_content(piece: &str) -> Value {
    json!({"type": "content", "content": {"type": "text", "text": piece}})
}

pub fn started(id: &str, tool: &str, input: &str) -> Event {
    Event::ToolStarted {
        id: id.to_owned(),
        tool: tool.to_owned(),
        input: input.to_owned(),
    }
}

pub fn finished(id: &str, output: &str, failed: bool) -> Event {
    Event::ToolFinished {
        id: id.to_owned(),
        output: output.to_owned(),
        failed,
    }
}
