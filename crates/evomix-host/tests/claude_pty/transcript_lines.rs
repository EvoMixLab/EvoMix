//! Which lines of a transcript belong to the conversation, and which do not.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{Block, Record, Transcript, Usage};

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
fn a_line_of_a_side_agent_is_not_part_of_the_conversation() {
    let mut transcript = Transcript::default();
    let mut said = assistant(
        "a1",
        json!([{"type": "text", "text": "Sub-agent text."}]),
        json!({}),
    );
    said["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &said), None);

    let mut result = user(
        "u1",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]),
    );
    result["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &result), None);

    let mut call = assistant(
        "a2",
        json!([{"type": "tool_use", "id": "toolu_2", "name": "Bash", "input": {}}]),
        json!({}),
    );
    call["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &call), None);

    let mut main = assistant(
        "a3",
        json!([{"type": "text", "text": "Main text."}]),
        json!({}),
    );
    main["isSidechain"] = json!(false);
    assert!(matches!(
        take(&mut transcript, &main),
        Some(Record::Assistant { .. })
    ));
}

#[test]
fn an_interrupt_marker_is_not_something_the_person_wrote() {
    let mut transcript = Transcript::default();
    // The line Claude Code 2.1.358 writes when a turn is interrupted.
    let marker = json!({
        "type": "user",
        "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]},
        "rowSource": "harness",
        "interruptedMessageId": "msg_f37d461edac1",
        "isSidechain": false,
    });
    assert_eq!(take(&mut transcript, &marker), None);

    let mut harness = user("u1", json!([{"type": "text", "text": "system words"}]));
    harness["rowSource"] = json!("harness");
    assert_eq!(take(&mut transcript, &harness), None);

    let mut interrupted = user("u2", json!("[Request interrupted by user]"));
    interrupted["interruptedMessageId"] = json!("msg_1");
    assert_eq!(take(&mut transcript, &interrupted), None);

    let mut meta = user("u3", json!("<command-name>/clear</command-name>"));
    meta["isMeta"] = json!(true);
    assert_eq!(take(&mut transcript, &meta), None);

    let mut summary = user(
        "u4",
        json!("This session is being continued from a previous conversation."),
    );
    summary["isCompactSummary"] = json!(true);
    assert_eq!(take(&mut transcript, &summary), None);

    let mut notice = user("u5", json!("Background task finished."));
    notice["origin"] = json!({"kind": "task-notification"});
    assert_eq!(take(&mut transcript, &notice), None);

    let mut person = user("u6", json!("Carry on."));
    person["isSidechain"] = json!(false);
    person["rowSource"] = Value::Null;
    person["origin"] = json!({"kind": "user"});
    assert_eq!(
        take(&mut transcript, &person),
        Some(Record::User {
            uuid: "u6".to_owned(),
            text: "Carry on.".to_owned(),
        })
    );
}

#[test]
fn an_api_error_line_is_not_something_the_assistant_wrote() {
    let mut transcript = Transcript::default();
    let mut line = assistant(
        "a1",
        json!([{"type": "text", "text": "API Error: Rate limit reached"}]),
        json!({}),
    );
    line["isApiErrorMessage"] = json!(true);

    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn an_empty_thinking_block_is_left_out() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "text", "text": "Done."},
        ]),
        json!({}),
    );

    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &line) else {
        panic!("not an assistant record");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
}

#[test]
fn an_assistant_line_with_only_empty_thinking_is_left_out() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "thinking", "thinking": ""}]),
        json!({}),
    );

    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn a_number_written_as_null_in_usage_keeps_the_line() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "text", "text": "Done."}]),
        json!({"input_tokens": 2, "cache_creation_input_tokens": null,
            "cache_read_input_tokens": 100, "output_tokens": 5}),
    );

    let Some(Record::Assistant { blocks, usage, .. }) = take(&mut transcript, &line) else {
        panic!("the line was lost");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
    assert_eq!(
        usage,
        Some(Usage {
            input_tokens: 2,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 100,
            output_tokens: 5,
        })
    );
}

#[test]
fn an_assistant_line_with_a_uuid_that_was_seen_is_used_once() {
    let mut transcript = Transcript::default();
    let line = assistant("a1", json!([{"type": "text", "text": "Done."}]), json!({}));

    assert!(take(&mut transcript, &line).is_some());
    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn the_lines_of_one_message_each_carry_the_usage_of_the_whole_message() {
    let mut transcript = Transcript::default();
    let mut lines = Vec::new();
    for (uuid, text, output) in [("a1", "One. ", 3), ("a2", "Two. ", 8), ("a3", "Three.", 12)] {
        let mut line = assistant(
            uuid,
            json!([{"type": "text", "text": text}]),
            json!({"input_tokens": 2, "output_tokens": output}),
        );
        line["message"]["id"] = json!("msg_shared");
        lines.push(line);
    }

    // Every line of a message repeats the usage so far: only the last one has the final count.
    let usages: Vec<Option<Usage>> = lines
        .iter()
        .map(|line| match take(&mut transcript, line) {
            Some(Record::Assistant { usage, .. }) => usage,
            other => panic!("not an assistant record: {other:?}"),
        })
        .collect();
    assert_eq!(
        usages
            .iter()
            .map(|usage| usage.map(|u| u.output_tokens))
            .collect::<Vec<_>>(),
        [Some(3), Some(8), Some(12)]
    );
}

#[test]
fn only_a_prompt_the_person_typed_becomes_user_text() {
    let mut transcript = Transcript::default();
    // 1. A prompt the person typed: the content is a string, without `isMeta` or `rowSource`.
    let prompt = user("u1", json!("Fix the failing test."));
    assert_eq!(
        take(&mut transcript, &prompt),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "Fix the failing test.".to_owned(),
        })
    );
    // 2. A tool result: the content is an array of `tool_result` blocks.
    let result = user(
        "u2",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]),
    );
    assert!(matches!(
        take(&mut transcript, &result),
        Some(Record::ToolResults { .. })
    ));

    // 3. The marks of an interrupted turn, in both wordings Claude Code 2.1.358 writes.
    for (uuid, text) in [
        ("u3", "[Request interrupted by user]"),
        ("u4", "[Request interrupted by user for tool use]"),
    ] {
        let mut marker = user(uuid, json!([{"type": "text", "text": text}]));
        marker["rowSource"] = json!("harness");
        marker["interruptedMessageId"] = json!("msg_f37d461edac1");
        marker["isSidechain"] = json!(false);
        assert_eq!(take(&mut transcript, &marker), None, "{text}");
    }

    // 4. A reminder that Claude Code injects: `isMeta` is true.
    let mut reminder = user(
        "u5",
        json!("<system-reminder>Keep the style.</system-reminder>"),
    );
    reminder["isMeta"] = json!(true);
    assert_eq!(take(&mut transcript, &reminder), None);

    // 5. The echo of a shell command the person ran with `!`.
    let mut echo = user("u6", json!("!ls -la"));
    echo["rowSource"] = json!("local");
    assert_eq!(take(&mut transcript, &echo), None);

    // 6. A line of a side agent.
    let mut side = user("u7", json!("Sub-agent text."));
    side["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &side), None);
}

#[test]
fn a_pasted_text_in_a_user_line_is_unwrapped() {
    let mut transcript = Transcript::default();
    let wrapped =
        "\n\n<pasted_content id=\"a1b2\">\nline one\nline two\n</pasted_content id=\"a1b2\">\n";
    assert_eq!(
        take(&mut transcript, &user("u1", json!(wrapped))),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "line one\nline two".to_owned(),
        })
    );
    let blocks = json!([{"type": "text", "text": wrapped}]);
    assert_eq!(
        take(&mut transcript, &user("u2", blocks)),
        Some(Record::User {
            uuid: "u2".to_owned(),
            text: "line one\nline two".to_owned(),
        })
    );
}
