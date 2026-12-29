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
fn a_result_written_in_two_lines_is_shown_once() {
    let mut transcript = Transcript::default();
    let in_assistant = assistant(
        "a1",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]),
        json!({}),
    );
    let in_user = user(
        "u1",
        json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]),
    );

    assert_eq!(blocks_of(&mut transcript, &in_assistant).len(), 1);
    assert_eq!(take(&mut transcript, &in_user), None);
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
fn a_redacted_thought_is_left_out_and_an_unknown_block_shows_its_type() {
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
        [Block::Text("[document]".to_owned())]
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
