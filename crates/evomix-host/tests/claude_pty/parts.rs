//! What the parts of a tool result become, and what a part without a needed field does.

use serde_json::json;

use crate::claude_pty::transcript::{Record, ToolResult, Transcript};
use crate::common::{take, user};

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
fn a_result_field_of_the_wrong_shape_is_an_error() {
    let cases = [
        (
            json!({"type": "tool_result", "tool_use_id": "toolu_1", "is_error": "yes",
                "content": "ok"}),
            "a `tool_result` block has an `is_error` that is not a boolean",
        ),
        (
            json!({"type": "tool_result", "tool_use_id": "toolu_1", "content": 5}),
            "a `tool_result` block has a `content` of another shape",
        ),
    ];
    for (block, expected) in cases {
        let mut transcript = Transcript::default();
        let line = user("u1", json!([block])).to_string();
        let Err(error) = transcript.take(line.as_bytes()) else {
            panic!("not an error: {expected}");
        };
        assert!(error.message.contains(expected), "{}", error.message);
    }
}
