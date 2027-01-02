//! What Codex asks a person, and the line that each answer becomes.

mod commands;
mod connections;
mod files;
mod inputs;
mod names;
mod permissions;
mod recorded;
mod rights;
mod subagents;
mod tools;
mod withdrawn;

use evomix_host::Event;
use evomix_protocol::{About, Action, Answer, Approval, Detail, Grant, Refusals, Request};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{item, ready, start_turn};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const RIGHTS: &str = "item/permissions/requestApproval";
const TOOL: &str = "mcpServer/elicitation/request";

const ONCE: Answer = Answer::Allow { grants: Vec::new() };
const END: Answer = refuse(false);
const GO_ON: Answer = refuse(true);

const fn refuse(goes_on: bool) -> Answer {
    Answer::Refuse {
        reason: None,
        goes_on,
    }
}

fn for_the_session() -> Answer {
    Answer::Allow { grants: vec![0] }
}

/// Codex asks in the turn `turn-1` of its own thread, and about another tool call each time. `more` has
/// the fields that the case is about.
fn ask(talk: &mut Talk, id: u64, method: &str, more: Value) {
    ask_in(talk, "mine", "turn-1", id, method, more);
}

fn ask_in(talk: &mut Talk, thread: &str, turn: &str, id: u64, method: &str, more: Value) {
    let mut params = json!({"threadId": thread, "turnId": turn, "itemId": format!("call-{}", id + 1),
        "startedAtMs": 0, "reason": null});
    if let (Value::Object(params), Value::Object(more)) = (&mut params, more) {
        params.extend(more);
    }
    talk.receive(&json!({"id": id, "method": method, "params": params}).to_string());
}

/// A command as Codex 0.179.0 asks for it, without what the case is about.
fn command(line: &str) -> Value {
    json!({"kind": "command", "environmentId": "local", "command": line, "cwd": "/work",
        "commandActions": [{"type": "unknown", "command": "x"}],
        "proposedExecpolicyAmendment": ["x"], "availableDecisions": ["accept", "cancel"]})
}

fn with(mut params: Value, name: &str, value: Value) -> Value {
    params[name] = value;
    params
}

/// Codex reports a command, as it does before it asks for it.
fn begin_command(talk: &mut Talk) {
    begin_program(talk, "x");
}

fn begin_program(talk: &mut Talk, line: &str) {
    let call = json!({"type": "commandExecution", "id": "call-1", "command": line,
        "status": "inProgress"});
    item(talk, "item/started", call);
}

pub fn detail(name: &str, value: &str) -> Detail {
    Detail {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

pub fn approval(action: Action, grants: Vec<Grant>) -> Approval {
    Approval {
        action,
        details: Vec::new(),
        grants,
        only_subagent: false,
    }
}

/// A request of Codex itself that no reported tool call waits for.
pub fn request(approval: Approval) -> Request {
    Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals {
            ends_turn: true,
            goes_on: true,
            with_reason: true,
        },
        about: About::Approval(approval),
    }
}

pub fn asked(id: u64, request: Request) -> Event {
    Event::Asked {
        id: id.to_string(),
        request: Box::new(request),
    }
}

/// The only thing that Codex has asked.
fn only_approval(talk: &mut Talk) -> TestResult<Approval> {
    let events = talk.take_events();
    let [Event::Asked { request, .. }] = events.as_slice() else {
        return Err(format!("{events:?}").into());
    };
    let About::Approval(approval) = &request.about else {
        return Err(format!("{request:?}").into());
    };
    Ok(approval.clone())
}

/// Codex has gone on without an answer of a person, and the conversation says this.
fn is_refused(talk: &mut Talk, reason: &str) -> TestResult {
    is_refused_with(talk, &json!({"decision": "decline"}), reason)
}

fn is_refused_with(talk: &mut Talk, result: &Value, reason: &str) -> TestResult {
    assert_eq!(talk.take_lines()?, [json!({"id": 0, "result": result})]);
    assert_eq!(talk.take_events(), [Event::Failed(reason.to_owned())]);
    Ok(())
}

/// The line that Codex gets for this answer.
fn line_for(talk: &mut Talk, answer: &Answer) -> TestResult<Value> {
    talk.answer("0", answer);
    let mut lines = talk.take_lines()?;
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.pop().ok_or_else(|| "no line".into())
}

/// What the four answers become, for requests that only take a decision.
fn decisions(ask: impl Fn(&mut Talk)) -> TestResult {
    let decided = |word| json!({"id": 0, "result": {"decision": word}});
    answers(
        ask,
        [
            (ONCE, decided("accept")),
            (for_the_session(), decided("acceptForSession")),
            (END, decided("cancel")),
            (GO_ON, decided("decline")),
        ],
    )
}

/// The line that each of these answers becomes.
fn answers(
    ask: impl Fn(&mut Talk),
    lines: impl IntoIterator<Item = (Answer, Value)>,
) -> TestResult {
    for (answer, line) in lines {
        let mut talk = ready()?;
        start_turn(&mut talk, "turn-1");
        ask(&mut talk);
        assert_eq!(line_for(&mut talk, &answer)?, line);
        talk.answer("0", &answer);
        assert!(talk.take_lines()?.is_empty(), "one answer counts");
    }
    Ok(())
}

/// The line with which EvoMix ends a turn that no answer would end.
fn interrupt(turn: &str) -> Value {
    json!({"id": format!("interrupt:{turn}"), "method": "turn/interrupt",
        "params": {"threadId": "mine", "turnId": turn}})
}
