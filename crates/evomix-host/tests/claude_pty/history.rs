//! What a transcript holds for `session/load`: the messages that count, and where the live part
//! begins.

use serde_json::{Value, json};

use crate::claude_pty::history;
use crate::claude_pty::transcript::{Block, Record};

fn user(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "parentUuid": parent,
        "message": {"role": "user", "content": text}})
}

fn assistant(uuid: &str, parent: Option<&str>, message_id: &str, text: &str) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parentUuid": parent,
        "message": {"id": message_id, "model": "claude-test",
            "content": [{"type": "text", "text": text}], "usage": {}}})
}

fn end_row(uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": "system", "subtype": "turn_duration", "uuid": uuid, "parentUuid": parent,
        "durationMs": 5})
}

fn bytes(lines: &[Value]) -> Vec<u8> {
    lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>()
        .into_bytes()
}

fn texts(records: &[Record]) -> Vec<String> {
    records
        .iter()
        .map(|record| match record {
            Record::User { text, .. } => format!("user: {text}"),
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
fn an_unreadable_line_is_counted_and_left_out() {
    let mut lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]);
    lines.extend_from_slice(b"{this line cannot be read\n");
    lines.extend(bytes(&[
        user("u2", Some("a1"), "Again"),
        assistant("a2", Some("u2"), "msg_2", "Yes."),
    ]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        [
            "user: Hello again",
            "assistant: Hi.",
            "user: Again",
            "assistant: Yes."
        ]
    );
}

#[test]
fn a_line_that_cannot_be_read_keeps_the_chain_together() {
    let broken = json!({"type": "user", "uuid": "bad", "parentUuid": "u1",
        "message": {"role": "user", "content": [{"type": "text"}]}});
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        broken,
        assistant("a1", Some("bad"), "msg_1", "Hi."),
    ]);
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        ["user: Hello again", "assistant: Hi."]
    );
}

#[test]
fn rows_before_the_first_message_count_only_on_the_chain() {
    let apart = bytes(&[
        assistant("a0", None, "msg_0", "Apart."),
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]);
    assert_eq!(
        texts(&history::read(&apart).records),
        ["user: Hello again", "assistant: Hi."]
    );
    let joined = bytes(&[
        assistant("a0", None, "msg_0", "First."),
        user("u1", Some("a0"), "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]);
    assert_eq!(
        texts(&history::read(&joined).records),
        ["assistant: First.", "user: Hello again", "assistant: Hi."]
    );
}

#[test]
fn a_row_read_twice_counts_once() {
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
        end_row("e1", Some("a1")),
    ]);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        ["user: Hello again", "assistant: Hi."]
    );
}

#[test]
fn a_last_line_without_its_newline_waits_for_the_tailer() {
    let complete = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]);
    let partial = br#"{"type":"user","uuid":"u2","parentUuid":"a1","message":{"role":"user","content":"Later"}}"#;
    let mut lines = complete.clone();
    lines.extend_from_slice(partial);
    let history = history::read(&lines);

    assert_eq!(
        texts(&history.records),
        ["user: Hello again", "assistant: Hi."]
    );
    assert_eq!(history.offset, complete.len() as u64);
}

#[test]
fn the_reader_goes_on_with_the_rows_it_has_read() {
    let lines = bytes(&[
        user("u1", None, "Hello again"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]);
    let mut history = history::read(&lines);

    let again = history
        .reader
        .take(format!("{}\n", user("u1", None, "Hello again")).as_bytes());
    assert!(
        matches!(again, Ok(None)),
        "a row already read is not read again"
    );
    let next = history
        .reader
        .take(format!("{}\n", user("u2", Some("a1"), "Again")).as_bytes());
    assert!(
        matches!(next, Ok(Some(Record::User { text, .. })) if text == "Again"),
        "a new row is read"
    );
}
