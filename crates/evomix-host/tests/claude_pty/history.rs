//! What a transcript holds for `session/load`: the messages that count, and where the live part
//! begins.

use serde_json::{Value, json};

use crate::claude_pty::history;
use crate::claude_pty::transcript::{Block, Record};

pub(crate) fn user(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "parentUuid": parent,
        "message": {"role": "user", "content": text}})
}

pub(crate) fn assistant(uuid: &str, parent: Option<&str>, message_id: &str, text: &str) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parentUuid": parent,
        "message": {"id": message_id, "model": "claude-test",
            "content": [{"type": "text", "text": text}], "usage": {}}})
}

pub(crate) fn end_row(uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": "system", "subtype": "turn_duration", "uuid": uuid, "parentUuid": parent,
        "durationMs": 5})
}

pub(crate) fn bytes(lines: &[Value]) -> Vec<u8> {
    lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>()
        .into_bytes()
}

pub(crate) fn texts(records: &[Record]) -> Vec<String> {
    records
        .iter()
        .map(|record| match record {
            Record::User { text, .. } => format!("user: {text}"),
            Record::Prompt { .. } => "prompt".to_owned(),
            Record::Assistant { blocks, .. } => {
                let joined: String = blocks
                    .iter()
                    .filter_map(|block| match block {
                        Block::Text(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                format!("assistant: {joined}")
            }
            Record::ToolResults { results, .. } => format!("results: {}", results.len()),
            Record::TurnEnd(_) => "end".to_owned(),
            Record::FailedMcpServers(_) => "failed mcp".to_owned(),
        })
        .collect()
}

#[test]
fn the_messages_of_a_conversation_are_kept_in_their_order_without_turn_ends() {
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
        end_row("e1", Some("a1")),
        user("u2", Some("e1"), "Again"),
        assistant("a2", Some("u2"), "msg_2", "Yes."),
        end_row("e2", Some("a2")),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        [
            "user: Hello again",
            "assistant: Hi.",
            "user: Again",
            "assistant: Yes."
        ]
    );
    assert_eq!(history.offset, lines.len() as u64);
    assert_eq!(history.unreadable, 0);
}

#[test]
fn a_message_taken_back_is_left_out_with_everything_up_to_the_next_message() {
    let lines = bytes(&[
        user("u1", None, "Taken back"),
        assistant("a1", Some("u1"), "msg_1", "Old answer."),
        user("u2", None, "Kept"),
        assistant("a2", Some("u2"), "msg_2", "New answer."),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        ["user: Kept", "assistant: New answer."]
    );
}

#[test]
fn a_message_taken_back_in_the_middle_leaves_the_messages_around_it() {
    let lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        user("u2", Some("u1"), "Taken back"),
        assistant("a2", Some("u2"), "msg_2", "Two."),
        user("u3", Some("u1"), "Third"),
        assistant("a3", Some("u3"), "msg_3", "Three."),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        [
            "user: First",
            "assistant: One.",
            "user: Third",
            "assistant: Three."
        ]
    );
}

#[test]
fn a_row_beside_the_chain_stays_with_its_message() {
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Part one. "),
        assistant("a2", Some("u1"), "msg_1", "Part two."),
        end_row("e1", Some("a2")),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        [
            "user: Hello again",
            "assistant: Part one. ",
            "assistant: Part two."
        ]
    );
}

#[test]
fn a_summary_leads_back_through_its_logical_parent() {
    let summary = json!({"type": "user", "uuid": "s1", "parentUuid": null,
        "logicalParentUuid": "a1", "isCompactSummary": true,
        "message": {"role": "user", "content": "The summary."}});
    let lines = bytes(&[
        user("u1", None, "Before"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        summary,
        user("u2", Some("s1"), "After"),
        assistant("a2", Some("u2"), "msg_2", "Two."),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        [
            "user: Before",
            "assistant: One.",
            "user: After",
            "assistant: Two."
        ]
    );
}

#[test]
fn a_side_agent_row_does_not_join_the_chain() {
    let side = json!({"type": "assistant", "uuid": "sc1", "parentUuid": "u1",
        "isSidechain": true,
        "message": {"id": "msg_side", "model": "claude-test",
            "content": [{"type": "text", "text": "Side."}], "usage": {}}});
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
        side,
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        ["user: Hello again", "assistant: Hi."]
    );
}

#[test]
fn a_damaged_line_does_not_hide_the_messages_before_it() {
    let mut lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
    ]);
    // A line that was cut off while Claude Code wrote it: its uuid is lost with it.
    lines.extend_from_slice(b"{\"type\":\"assistant\",\"uuid\":\"lost\",\"parentUuid\":\"a1\"\n");
    lines.extend(bytes(&[
        user("u2", Some("lost"), "Second"),
        assistant("a2", Some("u2"), "msg_2", "Two."),
    ]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        [
            "user: First",
            "assistant: One.",
            "user: Second",
            "assistant: Two."
        ]
    );
}

#[test]
fn a_row_on_the_chain_after_a_taken_back_message_stays() {
    // Work that Claude Code started itself reports a `user` row that is no message of the person;
    // the answer to it is on the chain, although the message before it was taken back.
    let notification = json!({"type": "user", "uuid": "bg1", "parentUuid": null,
        "origin": {"kind": "task-notification"},
        "message": {"role": "user", "content": "A background task has finished."}});
    let lines = bytes(&[
        user("u1", None, "Taken back"),
        assistant("a1", Some("u1"), "msg_1", "Old answer."),
        notification,
        assistant("a2", Some("bg1"), "msg_2", "Answer to the work."),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        ["prompt", "assistant: Answer to the work."]
    );
}
