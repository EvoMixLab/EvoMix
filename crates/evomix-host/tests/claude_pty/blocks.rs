//! What the blocks of a message become, and what a block without a needed field does.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{Block, Record, ToolResult, ToolUse, Transcript};
use crate::common::{assistant, take, user};

fn blocks_of(transcript: &mut Transcript, line: &Value) -> Vec<Block> {
    match take(transcript, line) {
        Some(Record::Assistant { blocks, .. }) => blocks,
        other => panic!("not an assistant record: {other:?}"),
    }
}

#[test]
fn a_server_tool_call_and_an_mcp_tool_call_are_tool_calls() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([
            {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search",
                "input": {"query": "rust"}},
            {"type": "mcp_tool_use", "id": "mcptoolu_1", "name": "search",
                "server_name": "docs", "input": {}},
        ]),
        json!({}),
    );

    assert_eq!(
        blocks_of(&mut transcript, &line),
        [
            Block::ToolUse(ToolUse {
                id: "srvtoolu_1".to_owned(),
                name: "web_search".to_owned(),
                input: json!({"query": "rust"}),
            }),
            Block::ToolUse(ToolUse {
                id: "mcptoolu_1".to_owned(),
                name: "search".to_owned(),
                input: json!({}),
            }),
        ]
    );
}

#[test]
fn a_repeated_server_or_mcp_tool_call_is_shown_once() {
    let mut transcript = Transcript::default();
    let call = json!([{"type": "mcp_tool_use", "id": "mcptoolu_1", "name": "search", "input": {}}]);
    assert!(take(&mut transcript, &assistant("a1", call.clone(), json!({}))).is_some());
    assert_eq!(
        take(&mut transcript, &assistant("a2", call, json!({}))),
        None
    );
}

#[test]
fn a_result_in_an_assistant_line_is_the_result_of_its_call() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "mcp_tool_result", "tool_use_id": "mcptoolu_1",
            "content": [{"type": "text", "text": "found"}], "is_error": false}]),
        json!({}),
    );

    assert_eq!(
        blocks_of(&mut transcript, &line),
        [Block::ToolResult(ToolResult {
            tool_use_id: "mcptoolu_1".to_owned(),
            is_error: false,
            text: "found".to_owned(),
        })]
    );
}

#[test]
fn a_tool_reference_part_gives_the_tool_name_and_other_parts_their_type() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": [
            {"type": "text", "text": "one"},
            {"type": "tool_reference", "tool_name": "WebFetch"},
            {"type": "image", "source": {}},
            {"type": "something_else", "x": 1},
        ]}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![ToolResult {
                tool_use_id: "toolu_1".to_owned(),
                is_error: false,
                text: "one\nWebFetch\n[image]\n[something_else]".to_owned(),
            }],
            text: None,
        })
    );
}

#[test]
fn a_result_that_is_one_part_is_read_like_a_list_of_one() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1",
            "content": {"type": "text", "text": "one"}}]),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![ToolResult {
                tool_use_id: "toolu_1".to_owned(),
                is_error: false,
                text: "one".to_owned(),
            }],
            text: None,
        })
    );
}

#[test]
fn a_redacted_thought_is_left_out_and_an_unknown_block_keeps_its_type() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([
            {"type": "redacted_thinking", "data": "xyz"},
            {"type": "document", "source": {}},
        ]),
        json!({}),
    );

    assert_eq!(
        blocks_of(&mut transcript, &line),
        [Block::Other("document".to_owned())]
    );
}

#[test]
fn an_unknown_block_in_an_assistant_line_is_a_block_of_its_own() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "text", "text": "Done."}, {"type": "document", "source": {}}]),
        json!({}),
    );

    assert_eq!(
        blocks_of(&mut transcript, &line),
        [
            Block::Text("Done.".to_owned()),
            Block::Other("document".to_owned()),
        ]
    );
}

#[test]
fn an_unknown_block_in_a_prompt_shows_its_type() {
    let mut transcript = Transcript::default();
    let line = user("u1", json!([{"type": "document", "source": {}}]));

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "[document]".to_owned(),
        })
    );
}

#[test]
fn a_block_that_lacks_a_field_is_an_error() {
    let cases = [
        (json!([{"type": "text"}]), "a `text` block has no `text`"),
        (
            json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash"}]),
            "a `tool_use` block has no `input`",
        ),
        (
            json!([{"type": "mcp_tool_use", "name": "search", "input": {}}]),
            "a `mcp_tool_use` block has no `id`",
        ),
    ];
    for (content, expected) in cases {
        let mut transcript = Transcript::default();
        let line = assistant("a1", content, json!({})).to_string();
        let Err(error) = transcript.take(line.as_bytes()) else {
            panic!("not an error: {expected}");
        };
        assert!(error.message.contains(expected), "{}", error.message);
    }

    let mut transcript = Transcript::default();
    let line = user("u1", json!([{"type": "tool_result", "content": "ok"}])).to_string();
    let Err(error) = transcript.take(line.as_bytes()) else {
        panic!("not an error");
    };
    assert!(
        error
            .message
            .contains("a `tool_result` block has no `tool_use_id`"),
        "{}",
        error.message
    );
}

#[test]
fn a_part_that_lacks_a_field_is_an_error() {
    let cases = [
        (json!([{"type": "text"}]), "a `text` part has no `text`"),
        (
            json!([{"type": "tool_reference"}]),
            "a `tool_reference` part has no `tool_name`",
        ),
        (json!([{"x": 1}]), "a part with no `type`"),
        (json!(["loose"]), "a part that is not an object"),
    ];
    for (content, expected) in cases {
        let mut transcript = Transcript::default();
        let line = user(
            "u1",
            json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": content}]),
        )
        .to_string();
        let Err(error) = transcript.take(line.as_bytes()) else {
            panic!("not an error: {expected}");
        };
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

#[test]
fn an_empty_paste_in_a_prompt_block_is_left_out() {
    let mut transcript = Transcript::default();
    let line = user(
        "u1",
        json!([{"type": "text",
            "text": "\n\n<pasted_content id=\"a1b2\">\n\n</pasted_content id=\"a1b2\">\n"}]),
    );

    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn an_assistant_line_without_a_message_id_or_content_is_an_error() {
    let mut without_id = assistant("a1", json!([{"type": "text", "text": "Hi."}]), json!({}));
    if let Some(message) = without_id["message"].as_object_mut() {
        message.remove("id");
    }
    let mut transcript = Transcript::default();
    let line = without_id.to_string();
    assert!(transcript.take(line.as_bytes()).is_err());

    let mut without_content = assistant("a2", json!([]), json!({}));
    if let Some(message) = without_content["message"].as_object_mut() {
        message.remove("content");
    }
    let line = without_content.to_string();
    assert!(transcript.take(line.as_bytes()).is_err());
}

#[test]
fn a_broken_result_does_not_hide_a_later_one() {
    let mut transcript = Transcript::default();
    let broken = user(
        "u1",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": [{"type": "text"}]}]),
    )
    .to_string();
    assert!(transcript.take(broken.as_bytes()).is_err());

    let good = user(
        "u2",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]),
    );
    assert!(matches!(
        take(&mut transcript, &good),
        Some(Record::ToolResults { .. })
    ));
}
