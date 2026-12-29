//! What the lines of a transcript say.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{Block, Record, ToolResult, ToolUse, Transcript, Usage};

fn take(transcript: &mut Transcript, line: &Value) -> Option<Record> {
    transcript.take(line.to_string().as_bytes())
}

fn user(uuid: &str, content: Value) -> Value {
    json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": content}})
}

fn assistant(uuid: &str, content: Value, usage: Value) -> Value {
    json!({
        "type": "assistant",
        "uuid": uuid,
        "message": {"id": "msg_1", "role": "assistant", "content": content, "usage": usage},
    })
}

#[test]
fn what_the_person_wrote_is_a_user_record() {
    let mut transcript = Transcript::default();
    let line = user("u1", json!("Fix the failing test."));

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "Fix the failing test.".to_owned(),
        })
    );
}

#[test]
fn text_blocks_of_the_person_are_joined() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"type": "text", "text": "First."}, {"type": "image", "source": {}},
            {"type": "text", "text": "Second."}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "First.\nSecond.".to_owned(),
        })
    );
}

#[test]
fn an_assistant_line_gives_its_blocks_and_usage() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([
            {"type": "thinking", "thinking": "Let me look.", "signature": "sig"},
            {"type": "text", "text": "I will read the file."},
            {"type": "tool_use", "id": "toolu_1", "name": "Read",
                "input": {"file_path": "/work/a.rs"}, "caller": {"type": "direct"}},
            {"type": "redacted_thinking", "data": "xyz"},
        ]),
        json!({"input_tokens": 2, "cache_creation_input_tokens": 160,
            "cache_read_input_tokens": 18525, "output_tokens": 111,
            "service_tier": "standard", "cache_creation": {"ephemeral_5m_input_tokens": 0}}),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::Assistant {
            uuid: "a1".to_owned(),
            message_id: "msg_1".to_owned(),
            blocks: vec![
                Block::Thinking("Let me look.".to_owned()),
                Block::Text("I will read the file.".to_owned()),
                Block::ToolUse(ToolUse {
                    id: "toolu_1".to_owned(),
                    name: "Read".to_owned(),
                    input: json!({"file_path": "/work/a.rs"}),
                }),
            ],
            usage: Some(Usage {
                input_tokens: 2,
                cache_creation_input_tokens: 160,
                cache_read_input_tokens: 18525,
                output_tokens: 111,
            }),
        })
    );
}

#[test]
fn an_assistant_line_without_usage_has_none() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "text", "text": "Done."}]),
        Value::Null,
    );
    let mut line = line;
    if let Some(message) = line["message"].as_object_mut() {
        message.remove("usage");
    }

    let Some(Record::Assistant { usage, blocks, .. }) = take(&mut transcript, &line) else {
        panic!("not an assistant record");
    };
    assert_eq!(usage, None);
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
}

#[test]
fn a_tool_result_line_gives_what_the_tool_returned() {
    let mut transcript = Transcript::default();
    let line = user(
        "u2",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "File created.",
            "is_error": false}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u2".to_owned(),
            results: vec![ToolResult {
                tool_use_id: "toolu_1".to_owned(),
                is_error: false,
                text: "File created.".to_owned(),
            }],
        })
    );
}

#[test]
fn the_parts_of_a_tool_result_are_joined() {
    let mut transcript = Transcript::default();
    let line = user(
        "u3",
        json!([
            {"tool_use_id": "toolu_1", "type": "tool_result", "is_error": true,
                "content": [{"type": "text", "text": "line one"},
                    {"type": "image", "source": {}}, {"type": "text", "text": "line two"}]},
            {"tool_use_id": "toolu_2", "type": "tool_result"},
        ]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u3".to_owned(),
            results: vec![
                ToolResult {
                    tool_use_id: "toolu_1".to_owned(),
                    is_error: true,
                    text: "line one\n[image]\nline two".to_owned(),
                },
                ToolResult {
                    tool_use_id: "toolu_2".to_owned(),
                    is_error: false,
                    text: String::new(),
                },
            ],
        })
    );
}

#[test]
fn lines_of_other_kinds_are_ignored() {
    let mut transcript = Transcript::default();
    let lines = [
        json!({"type": "api-request-blob", "sessionId": "s", "hash": "h",
            "message": {"role": "user", "content": [{"type": "tool_use", "id": "toolu_dup",
                "name": "Bash", "input": {}}]}}),
        json!({"type": "attachment", "uuid": "x", "attachment": {"type": "date"}}),
        json!({"type": "summary", "summary": "A summary"}),
        json!({"type": "system", "subtype": "compact_boundary", "uuid": "y"}),
        json!({"type": "queue-operation", "operation": "enqueue"}),
    ];

    for line in lines {
        assert_eq!(take(&mut transcript, &line), None, "{line}");
    }
}

#[test]
fn a_line_that_is_not_readable_is_ignored() {
    let mut transcript = Transcript::default();

    assert_eq!(transcript.take(b"{not json"), None);
    assert_eq!(
        transcript.take(br#"{"type": "user", "message": {"content": "x"}}"#),
        None
    );
}

#[test]
fn a_line_with_a_uuid_that_was_seen_is_used_once() {
    let mut transcript = Transcript::default();
    let line = user("u1", json!("Hello"));

    assert!(take(&mut transcript, &line).is_some());
    assert_eq!(take(&mut transcript, &line), None);
    assert!(take(&mut transcript, &user("u2", json!("Hello"))).is_some());
}

#[test]
fn the_lines_of_one_message_are_all_kept() {
    let mut transcript = Transcript::default();
    let mut thinking = assistant(
        "a1",
        json!([{"type": "thinking", "thinking": "Hmm."}]),
        json!({}),
    );
    let mut text = assistant("a2", json!([{"type": "text", "text": "Done."}]), json!({}));
    // Claude Code writes each block of a message as its own line; the lines share `message.id`.
    for line in [&mut thinking, &mut text] {
        line["message"]["id"] = json!("msg_shared");
    }

    let first = take(&mut transcript, &thinking);
    let second = take(&mut transcript, &text);

    assert_eq!(
        first,
        Some(Record::Assistant {
            uuid: "a1".to_owned(),
            message_id: "msg_shared".to_owned(),
            blocks: vec![Block::Thinking("Hmm.".to_owned())],
            usage: Some(Usage::default()),
        })
    );
    assert_eq!(
        second,
        Some(Record::Assistant {
            uuid: "a2".to_owned(),
            message_id: "msg_shared".to_owned(),
            blocks: vec![Block::Text("Done.".to_owned())],
            usage: Some(Usage::default()),
        })
    );
}

#[test]
fn a_repeated_tool_call_or_result_under_another_uuid_is_dropped() {
    let mut transcript = Transcript::default();
    let call =
        json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ls"}}]);
    let first = assistant("a1", call.clone(), json!({}));
    let mixed = assistant(
        "a2",
        json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ls"}},
        {"type": "text", "text": "Done."}]),
        json!({}),
    );
    let only = assistant("a3", call, json!({}));

    assert!(take(&mut transcript, &first).is_some());
    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &mixed) else {
        panic!("mixed line lost");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
    assert_eq!(take(&mut transcript, &only), None);

    let result = json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]);
    assert!(take(&mut transcript, &user("u1", result.clone())).is_some());
    assert_eq!(take(&mut transcript, &user("u2", result)), None);
    let two = json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"},
        {"tool_use_id": "toolu_2", "type": "tool_result", "content": "ok too"}]);
    let Some(Record::ToolResults { results, .. }) = take(&mut transcript, &user("u3", two)) else {
        panic!("results lost");
    };
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].tool_use_id, "toolu_2");
}
