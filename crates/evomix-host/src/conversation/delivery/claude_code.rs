//! Delivery to Claude Code, as far as the host needs it: a message that Claude Code refuses is
//! reported as blocked, and the messages after it go on. A change that nobody can see is refused.

use serde_json::{Value, json};

use super::Delivery;
use crate::attachments::Files;
use crate::message::Message;
use crate::session::Unread;
use crate::{ClaudeCode, Event, MessageId, Setup};

const REFUSAL: &str = "a slash command runs without a hook and can open a menu nobody sees";

fn opened() -> Delivery<ClaudeCode> {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        model: None,
    };
    let unread = Unread {
        messages: Vec::new(),
        files: Files::new(setup.folder.as_path().into(), [].into()),
    };
    let mut delivery = Delivery::new(ClaudeCode::new(), unread);
    delivery.start(&setup);
    let answer = json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1}});
    delivery.receive(&answer.to_string());
    let session = json!({"jsonrpc": "2.0", "id": 2, "result": {"sessionId": "s1"}});
    let opened = delivery.receive(&session.to_string());
    assert_eq!(
        opened.events,
        [Event::Ready {
            session: "s1".to_owned()
        }]
    );
    delivery
}

fn read(lines: &[String]) -> Result<Vec<Value>, serde_json::Error> {
    lines
        .iter()
        .map(|line| serde_json::from_str(line))
        .collect()
}

#[test]
fn a_refused_message_is_blocked_and_the_next_one_goes_alone() -> Result<(), serde_json::Error> {
    let mut delivery = opened();
    delivery.message(1, message("1", "/foo"));
    let refused = json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32602, "message": REFUSAL}});
    let reaction = delivery.receive(&refused.to_string());

    let reason = format!(
        "EvoMix cannot send this message to Claude Code.\nChange the message, and then send it again.\n{REFUSAL}"
    );
    let blocked = Event::Blocked {
        first: 1,
        through: 1,
        reason,
    };
    assert_eq!(reaction.events, [blocked, Event::Waiting]);
    assert!(!reaction.stop, "the session goes on");

    let next = delivery.message(2, message("2", "hello"));
    let sent = json!({"jsonrpc": "2.0", "id": 4, "method": "session/prompt",
        "params": {"sessionId": "s1", "prompt": [{"type": "text", "text": "hello"}]}});
    assert_eq!(read(&next.lines)?, [sent]);
    Ok(())
}

/// Otherwise Claude Code would read that the person has declined it.
#[test]
fn a_change_that_nobody_can_see_is_refused_with_the_reason() -> Result<(), serde_json::Error> {
    let mut delivery = opened();
    delivery.message(1, message("1", "Fix it."));
    let input = json!({"file_path": "/work/a", "old_string": "a", "new_string": "b"});
    let option = |id: &str| json!({"optionId": id, "name": id, "kind": "reject_once"});
    let request = json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission",
        "params": {"sessionId": "s1", "_meta": {"evomix/tool": "Edit"},
            "options": [option("reject-once"), option("reject-with-reason")],
            "toolCall": {"toolCallId": "t1", "title": "Edit a", "rawInput": input}}});

    let reaction = delivery.receive(&request.to_string());

    let refused = json!({"jsonrpc": "2.0", "id": "p1", "result": {
        "outcome": {"outcome": "selected", "optionId": "reject-with-reason"},
        "_meta": {"evomix/reason": "EvoMix could not show this to the person, so it declined this."}}});
    assert_eq!(read(&reaction.lines)?, [refused]);
    assert!(!reaction.stop, "the session goes on");
    Ok(())
}

fn message(id: &str, text: &str) -> Message {
    Message {
        id: MessageId(id.to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    }
}
