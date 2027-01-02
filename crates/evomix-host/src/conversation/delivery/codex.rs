//! Delivery to Codex, as far as a refusal needs it: the reason goes to Codex as a message.

use evomix_protocol::Answer;
use serde_json::{Value, json};

use super::Delivery;
use crate::attachments::Files;
use crate::message::Message;
use crate::session::Unread;
use crate::{Codex, CodexSettings, MessageId, Setup};

type Tested = Result<(), serde_json::Error>;

const DECLINED: &str = r#"{"decision":"decline"}"#;

/// Codex works on a message. After this line, it wants a person to allow a command.
fn asking(line: &Value) -> Delivery<Codex> {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        model: None,
    };
    let unread = Unread {
        messages: Vec::new(),
        files: Files::new(setup.folder.as_path().into(), [].into()),
    };
    let mut delivery = Delivery::new(Codex::new(CodexSettings::default()), unread);
    delivery.start(&setup);
    delivery.receive(r#"{"id":1,"result":{}}"#);
    delivery.receive(r#"{"id":2,"result":{"thread":{"id":"mine"}}}"#);
    delivery.message(1, message("1", "Clean up."));
    for line in [
        json!({"method": "turn/started", "params": {"threadId": "mine", "turn": {"id": "turn-1"}}}),
        begins("call-1"),
        line.clone(),
        json!({"id": 0, "method": "item/commandExecution/requestApproval", "params": {
            "threadId": "mine", "turnId": "turn-1", "itemId": "call-1", "startedAtMs": 0,
            "command": "rm notes", "cwd": "/work"}}),
    ] {
        delivery.receive(&line.to_string());
    }
    delivery
}

fn begins(call: &str) -> Value {
    json!({"method": "item/started", "params": {"threadId": "mine", "turnId": "turn-1",
        "item": {"type": "commandExecution", "id": call, "command": "rm notes",
            "status": "inProgress"}}})
}

fn message(id: &str, text: &str) -> Message {
    Message {
        id: MessageId(id.to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    }
}

/// The text of each message, and the result of each answer.
fn said(lines: &[String]) -> Result<Vec<String>, serde_json::Error> {
    let lines = lines.iter().map(|line| serde_json::from_str(line));
    lines
        .map(|line: Result<Value, _>| {
            let line = line?;
            let text = line["params"]["input"][0]["text"].as_str();
            Ok(text.map_or_else(|| line["result"].to_string(), ToOwned::to_owned))
        })
        .collect()
}

fn refuse(delivery: &mut Delivery<Codex>) -> Result<Vec<String>, serde_json::Error> {
    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    let reason = message("2", "Keep the notes.");
    let reaction = delivery.answer("0", &refusal, Some((2, reason)), false);
    said(&reaction.lines)
}

#[test]
fn a_reason_reaches_codex_before_the_refusal() -> Tested {
    let mut delivery = asking(&json!({"method": "nothing", "params": {}}));
    assert_eq!(refuse(&mut delivery)?, ["Keep the notes.", DECLINED]);
    Ok(())
}

/// Codex waits for the answer then, and the host gives it no message before it goes on.
#[test]
fn after_an_error_the_reason_follows_the_refusal() -> Tested {
    let unknown =
        json!({"id": 9, "method": "item/unknown/request", "params": {"threadId": "mine"}});
    let mut delivery = asking(&unknown);
    assert_eq!(refuse(&mut delivery)?, [DECLINED]);

    let goes_on = delivery.receive(&begins("call-2").to_string());
    assert_eq!(said(&goes_on.lines)?, ["Keep the notes."]);
    Ok(())
}
