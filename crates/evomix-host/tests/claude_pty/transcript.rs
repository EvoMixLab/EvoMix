//! What the lines of a transcript say.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{
    Block, FailedMcpServer, Record, ToolResult, ToolUse, Transcript,
};
use crate::common::{assistant, take, user};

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
fn text_and_image_blocks_of_the_person_are_joined() {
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
            text: "First.\n[image]\nSecond.".to_owned(),
        })
    );
}

#[test]
fn a_prompt_that_is_only_an_image_is_still_kept() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png",
            "data": "iVBORw0KGgo="}}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "[image]".to_owned(),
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
        })
    );
    let Some(usage) = transcript.usage_of("msg_1") else {
        panic!("no usage");
    };
    assert_eq!(usage.input_tokens, 2);
    assert_eq!(usage.cache_creation_input_tokens, 160);
    assert_eq!(usage.cache_read_input_tokens, 18525);
    assert_eq!(usage.output_tokens, 111);
}

#[test]
fn an_assistant_line_without_usage_has_none() {
    let mut transcript = Transcript::default();
    let mut line = assistant(
        "a1",
        json!([{"type": "text", "text": "Done."}]),
        Value::Null,
    );
    if let Some(message) = line["message"].as_object_mut() {
        message.remove("usage");
    }

    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &line) else {
        panic!("not an assistant record");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
    assert_eq!(transcript.usage_of("msg_1"), None);
}

#[test]
fn a_line_of_only_spaces_is_not_an_error() {
    let mut transcript = Transcript::default();

    assert_eq!(transcript.take(b"  \r"), Ok(None));
}

#[test]
fn an_empty_prompt_is_left_out() {
    let mut transcript = Transcript::default();

    assert_eq!(take(&mut transcript, &user("u1", json!(""))), None);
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
            text: None,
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
            text: None,
        })
    );
}

#[test]
fn an_empty_line_is_not_an_error() {
    let mut transcript = Transcript::default();

    assert_eq!(transcript.take(b""), Ok(None));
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
        json!({"uuid": "x", "message": {"role": "user", "content": "no type"}}),
        json!({"type": 5}),
    ];

    for line in lines {
        assert_eq!(take(&mut transcript, &line), None, "{line}");
    }
}

#[test]
fn a_tool_result_whose_is_error_is_null_is_not_an_error() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok", "is_error": null}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![ToolResult {
                tool_use_id: "toolu_1".to_owned(),
                is_error: false,
                text: "ok".to_owned(),
            }],
            text: None,
        })
    );
}

#[test]
fn a_line_with_a_tool_result_and_text_keeps_both() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([
            {"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"},
            {"type": "text", "text": "and then?"},
        ]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![ToolResult {
                tool_use_id: "toolu_1".to_owned(),
                is_error: false,
                text: "ok".to_owned(),
            }],
            text: Some("and then?".to_owned()),
        })
    );
}

#[test]
fn an_empty_text_block_is_left_out() {
    let mut transcript = Transcript::default();
    let said = assistant(
        "a1",
        json!([{"type": "text", "text": ""}, {"type": "text", "text": "Done."}]),
        json!({}),
    );
    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &said) else {
        panic!("not an assistant record");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);

    let wrote = user(
        "u1",
        json!([{"type": "text", "text": ""}, {"type": "text", "text": "Hi."}]),
    );
    assert_eq!(
        take(&mut transcript, &wrote),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "Hi.".to_owned(),
        })
    );
}

#[test]
fn failed_mcp_servers_are_read_once_though_every_row_repeats_them() {
    let mut transcript = Transcript::default();
    let row = json!({"type": "attachment", "uuid": "m1", "attachment": {
        "type": "deferred_tools_delta", "pendingMcpServers": [],
        "failedMcpServers": [
            {"name": "fs", "errorCode": "ENOENT", "error": "spawn /nope ENOENT"},
            {"name": "slow", "errorCode": "CONNECT_TIMEOUT", "error": "no answer in 30 s"},
        ],
    }});
    let failed = |name: &str, code: &str, error: Option<&str>| FailedMcpServer {
        name: name.to_owned(),
        error_code: Some(code.to_owned()),
        error: error.map(str::to_owned),
    };

    assert_eq!(
        take(&mut transcript, &row),
        Some(Record::FailedMcpServers(vec![
            failed("fs", "ENOENT", Some("spawn /nope ENOENT")),
            failed("slow", "CONNECT_TIMEOUT", Some("no answer in 30 s")),
        ]))
    );
    let mut again = row.clone();
    again["uuid"] = json!("m2");
    again["attachment"]["failedMcpServers"] = json!([
        {"name": "fs", "errorCode": "ENOENT", "error": "spawn /nope ENOENT"},
        {"name": "third", "errorCode": "CONNECTION_CLOSED"},
    ]);
    assert_eq!(
        take(&mut transcript, &again),
        Some(Record::FailedMcpServers(vec![failed(
            "third",
            "CONNECTION_CLOSED",
            None
        )]))
    );
}
