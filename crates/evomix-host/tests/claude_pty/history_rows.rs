//! What a transcript holds for `session/load` besides the chain: unreadable lines, rows written
//! twice, and where the live part begins.

use serde_json::json;

use crate::claude_pty::history;
use crate::claude_pty::transcript::Record;
use crate::history::{assistant, bytes, end_row, texts, user};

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

#[test]
fn damaged_lines_at_the_start_do_not_break_the_walk() {
    let mut lines = b"garbage\n{\"cut\":\n{\"cut again\":\n".to_vec();
    lines.extend(bytes(&[
        user("u1", Some("gone"), "Hello"),
        assistant("a1", Some("u1"), "msg_1", "Hi."),
    ]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 3);
    assert_eq!(texts(&history.records), ["user: Hello", "assistant: Hi."]);
}

#[test]
fn nothing_before_a_damaged_line_is_taken_back() {
    // Nothing says which messages before the damaged line were taken back, so none is left out.
    let mut lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        user("ut", Some("a1"), "Taken back"),
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
    ]);
    lines.extend_from_slice(b"{not json\n");
    lines.extend(bytes(&[
        user("u2", Some("lost"), "Second"),
        assistant("a2", Some("u2"), "msg_3", "Two."),
    ]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        [
            "user: First",
            "assistant: One.",
            "user: Taken back",
            "assistant: Taken-back answer.",
            "user: Second",
            "assistant: Two."
        ]
    );
}

#[test]
fn an_unreadable_message_row_keeps_its_message_and_the_taken_back_ones_hidden() {
    let bad = json!({"type": "user", "uuid": "u2", "parentUuid": "a1",
        "message": {"role": "user", "content": [{"type": "text"}]}});
    let lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        user("ut", Some("a1"), "Taken back"),
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
        bad,
        assistant("a2", Some("u2"), "msg_3", "Two."),
    ]);
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        ["user: First", "assistant: One.", "assistant: Two."]
    );
}

#[test]
fn an_unreadable_taken_back_row_still_hides_its_answer() {
    let bad = json!({"type": "user", "uuid": "ut", "parentUuid": "a1",
        "message": {"role": "user", "content": [{"type": "text"}]}});
    let lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        bad,
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
        user("u2", Some("a1"), "Second"),
        assistant("a2", Some("u2"), "msg_3", "Two."),
    ]);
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
fn a_damaged_assistant_row_does_not_hide_the_rows_after_it() {
    // A `tool_use` block without `input`: the row cannot be read, and it starts no message.
    let bad = json!({"type": "assistant", "uuid": "x1", "parentUuid": "u1",
        "message": {"id": "msg_1", "model": "claude-test",
            "content": [{"type": "tool_use", "id": "t1", "name": "Read"}], "usage": {}}});
    let sibling = json!({"type": "assistant", "uuid": "a2", "parentUuid": "u1",
        "message": {"id": "msg_1", "model": "claude-test",
            "content": [{"type": "text", "text": "Beside."}], "usage": {}}});
    let lines = bytes(&[
        user("u1", None, "Hello"),
        bad,
        sibling,
        assistant("a3", Some("u1"), "msg_1", "Last."),
    ]);
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        ["user: Hello", "assistant: Beside.", "assistant: Last."]
    );
}

#[test]
fn a_damaged_tool_result_row_does_not_hide_the_rows_after_it() {
    // A `tool_result` block without `tool_use_id`: the row cannot be read, and it starts no message.
    let bad = json!({"type": "user", "uuid": "x1", "parentUuid": "u1",
        "message": {"role": "user", "content": [{"type": "tool_result", "content": "done"}]}});
    let lines = bytes(&[
        user("u1", None, "Hello"),
        bad,
        assistant("a2", Some("u1"), "msg_1", "Beside."),
        assistant("a3", Some("u1"), "msg_1", "Last."),
    ]);
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        ["user: Hello", "assistant: Beside.", "assistant: Last."]
    );
}

#[test]
fn a_cut_line_does_not_let_a_taken_back_answer_through() {
    let mut lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
    ]);
    // The user row of a taken-back message, cut off while Claude Code wrote it.
    lines.extend_from_slice(
        b"{\"type\":\"user\",\"uuid\":\"ut\",\"parentUuid\":\"a1\",\"message\":{\"role\":\"user\",\"content\":\"Taken back\"}\n",
    );
    lines.extend(bytes(&[
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
        user("u2", Some("a1"), "Second"),
        assistant("a2", Some("u2"), "msg_3", "Two."),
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
fn a_half_emoji_does_not_lose_the_chain() {
    // Claude Code cut a text in the middle of an emoji: the reader repairs it and the row counts.
    let mut lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
        user("ut", Some("a1"), "Taken back"),
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
    ]);
    lines.extend_from_slice(
        b"{\"type\":\"user\",\"uuid\":\"u2\",\"parentUuid\":\"a1\",\"message\":{\"role\":\"user\",\"content\":\"Second \\ud83d\"}}\n",
    );
    lines.extend(bytes(&[assistant("a2", Some("u2"), "msg_3", "Two.")]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 0);
    assert_eq!(
        texts(&history.records),
        [
            "user: First",
            "assistant: One.",
            "user: Second \u{fffd}",
            "assistant: Two."
        ]
    );
}

#[test]
fn a_row_after_a_hidden_row_of_a_cut_line_stays_hidden() {
    let mut lines = bytes(&[
        user("u1", None, "First"),
        assistant("a1", Some("u1"), "msg_1", "One."),
    ]);
    // The user row of a taken-back message, cut off while Claude Code wrote it.
    lines.extend_from_slice(
        b"{\"type\":\"user\",\"uuid\":\"ut\",\"parentUuid\":\"a1\",\"message\":{\"role\":\"user\",\"content\":\"Taken back\"}\n",
    );
    lines.extend(bytes(&[
        assistant("at", Some("ut"), "msg_2", "Taken-back answer."),
        assistant("at2", Some("at"), "msg_2", "More of the taken-back answer."),
        user("u2", Some("a1"), "Second"),
        assistant("a2", Some("u2"), "msg_3", "Two."),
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
fn a_row_beside_a_cut_row_of_the_message_stays() {
    // A damaged line on the chain takes nothing back; a readable row beside it still counts.
    let mut lines = bytes(&[user("u1", None, "Hello")]);
    lines.extend_from_slice(
        b"{\"type\":\"assistant\",\"uuid\":\"x1\",\"parentUuid\":\"u1\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-test\",\"content\":[{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"Read\"}]}}\n",
    );
    lines.extend(bytes(&[
        assistant("a2", Some("u1"), "msg_1", "Beside."),
        assistant("a3", Some("x1"), "msg_1", "Last."),
    ]));
    let history = history::read(&lines);

    assert_eq!(history.unreadable, 1);
    assert_eq!(
        texts(&history.records),
        ["user: Hello", "assistant: Beside.", "assistant: Last."]
    );
}
