//! Delivery to Claude Code, as far as the host needs it: a message that Claude Code refuses is
//! reported as blocked, and the messages after it go on.

use serde_json::{Value, json};

use super::Delivery;
use crate::attachments::Files;
use crate::message::Message;
use crate::session::Unread;
use crate::{Choices, ClaudeCode, Event, MessageId, Setup};

const REFUSAL: &str = "a slash command runs without a hook and can open a menu nobody sees";

#[test]
fn a_refused_message_is_blocked_and_the_next_one_goes_alone() -> Result<(), serde_json::Error> {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        choices: Choices::default(),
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
    let lines: Result<Vec<Value>, _> = next
        .lines
        .iter()
        .map(|line| serde_json::from_str(line))
        .collect();
    assert_eq!(lines?, [sent]);
    Ok(())
}

fn message(id: &str, text: &str) -> Message {
    Message {
        id: MessageId(id.to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    }
}
